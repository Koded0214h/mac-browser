#!/usr/bin/env python3
"""Reproducible resource benchmarks: Browser vs Brave vs Firefox (Stage 9).

Each run starts one browser with a fresh throwaway profile, opens local test
pages (served from benchmarks/pages, so there is no network variance), waits
for them to load, lets things settle, then samples every process the browser
spawned once a second:

  memory   physical footprint (what Activity Monitor shows), summed
  cpu      percent of one core, averaged over the sample window
  wakeups  CPU wakeups per second (an energy proxy; Intel Macs don't report
           per-process energy)

Pages report their own load time and, for the graphics page, frame rate.

  python3 benchmarks/run.py                         # everything (~15 min)
  python3 benchmarks/run.py --browsers browser --workloads idle,tabs-10
  python3 benchmarks/run.py --repeat 3

Results go to benchmarks/results/<timestamp>.json and .md.
Your real browser profiles are never used. Opening the other browsers puts
their windows on screen while a run is going.
"""

import argparse
import ctypes
import ctypes.util
import datetime
import http.server
import json
import os
import platform
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse

ROOT = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(ROOT)
PAGES = os.path.join(ROOT, "pages")
WIDTH, HEIGHT = 1280, 800

# ---------------------------------------------------------------- workloads

WORKLOADS = {
    # name: (page, tab count)
    "idle": ("blank.html", 1),
    "tabs-10": ("article.html", 10),
    "tabs-25": ("article.html", 25),
    "tabs-50": ("article.html", 50),
    "graphics": ("graphics.html", 1),
}

# ----------------------------------------------------------------- browsers


def browser_cmd(profile, urls, binary):
    env = dict(os.environ, HOME=profile)  # throwaway profile, wallpaper cache etc.
    env.pop("BROWSER_CAPTURE_PROFILE", None)
    return [binary, *urls], env


def brave_cmd(profile, urls, binary):
    return [
        binary,
        f"--user-data-dir={profile}",
        "--no-first-run",
        "--no-default-browser-check",
        f"--window-size={WIDTH},{HEIGHT}",
        *urls,
    ], None


def firefox_cmd(profile, urls, binary):
    prefs = {
        "browser.shell.checkDefaultBrowser": False,
        "browser.startup.homepage_override.mstone": "ignore",
        "browser.aboutwelcome.enabled": False,
        "datareporting.policy.dataSubmissionEnabled": False,
        "toolkit.telemetry.reportingpolicy.firstRun": False,
        "browser.sessionstore.resume_from_crash": False,
        "browser.tabs.warnOnClose": False,
        "browser.warnOnQuit": False,
        "app.update.auto": False,
        "app.update.checkInstallTime": False,
    }
    with open(os.path.join(profile, "user.js"), "w") as f:
        for k, v in prefs.items():
            f.write(f'user_pref("{k}", {json.dumps(v)});\n')
    return [binary, "-no-remote", "-profile", profile, "-width", str(WIDTH), "-height", str(HEIGHT), *urls], None


BROWSERS = {
    "browser": (browser_cmd, os.path.join(REPO, "target/release/browser")),
    "brave": (brave_cmd, "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser"),
    "firefox": (firefox_cmd, "/Applications/Firefox.app/Contents/MacOS/firefox"),
}

# ------------------------------------------------- per-process measurement

libc = ctypes.CDLL(ctypes.util.find_library("c"))


class RusageInfoV2(ctypes.Structure):
    _fields_ = [("uuid", ctypes.c_uint8 * 16)] + [
        (name, ctypes.c_uint64)
        for name in (
            "user_time", "system_time", "pkg_idle_wkups", "interrupt_wkups", "pageins",
            "wired_size", "resident_size", "phys_footprint", "proc_start_abstime",
            "proc_exit_abstime", "child_user_time", "child_system_time",
            "child_pkg_idle_wkups", "child_interrupt_wkups", "child_pageins",
            "child_elapsed_abstime", "diskio_bytesread", "diskio_byteswritten",
        )
    ]


class TimebaseInfo(ctypes.Structure):
    _fields_ = [("numer", ctypes.c_uint32), ("denom", ctypes.c_uint32)]


_tb = TimebaseInfo()
libc.mach_timebase_info(ctypes.byref(_tb))
TICKS_TO_NS = _tb.numer / _tb.denom


def rusage(pid):
    info = RusageInfoV2()
    if libc.proc_pid_rusage(pid, 2, ctypes.byref(info)) != 0:
        return None
    return {
        "cpu_ns": (info.user_time + info.system_time) * TICKS_TO_NS,
        "wakeups": info.pkg_idle_wkups + info.interrupt_wkups,
        "footprint": info.phys_footprint,
    }


def process_tree(root):
    """root plus all its descendants."""
    out = subprocess.run(["ps", "-Ao", "pid=,ppid="], capture_output=True, text=True).stdout
    children = {}
    pairs = [tuple(map(int, l.split())) for l in out.strip().splitlines() if l.strip()]
    for pid, ppid in pairs:
        children.setdefault(ppid, []).append(pid)
    tree, todo = [], [root]
    while todo:
        pid = todo.pop()
        tree.append(pid)
        todo.extend(children.get(pid, []))
    return tree


def snapshot(root):
    """Summed counters over the tree, keyed per pid for CPU deltas."""
    per = {}
    for pid in process_tree(root):
        r = rusage(pid)
        if r:
            per[pid] = r
    return per


# --------------------------------------------------------- report server


class Reports:
    def __init__(self):
        self.lock = threading.Lock()
        self.items = []

    def add(self, item):
        with self.lock:
            self.items.append(item)

    def for_run(self, run):
        with self.lock:
            return [i for i in self.items if i.get("run") == run]


def serve(reports):
    class Handler(http.server.SimpleHTTPRequestHandler):
        def __init__(self, *a, **k):
            super().__init__(*a, directory=PAGES, **k)

        def do_GET(self):
            url = urllib.parse.urlparse(self.path)
            if url.path == "/report":
                q = {k: v[0] for k, v in urllib.parse.parse_qs(url.query).items()}
                q["at"] = time.monotonic()
                reports.add(q)
                self.send_response(204)
                self.end_headers()
                return
            if url.path == "/favicon.ico":
                self.send_response(404)
                self.end_headers()
                return
            super().do_GET()

        def end_headers(self):
            self.send_header("Cache-Control", "no-store")
            super().end_headers()

        def log_message(self, *a):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


# ------------------------------------------------------------------- run


def stop(proc):
    tree = process_tree(proc.pid)
    try:
        proc.send_signal(signal.SIGTERM)
        proc.wait(timeout=10)
    except subprocess.TimeoutExpired:
        pass
    for pid in tree:  # only processes this run started
        try:
            os.kill(pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        pass


def warm_profile(name, port, reports):
    """Start the browser once on a fresh profile and quit, so first-run work
    (profile creation, caches, built-in extensions, telemetry setup) isn't
    measured. Each measured run starts from a copy of this profile."""
    make_cmd, binary = BROWSERS[name]
    profile = tempfile.mkdtemp(prefix=f"bench-{name}-warm-")
    run_id = f"warm-{name}"
    cmd, env = make_cmd(profile, [f"http://127.0.0.1:{port}/blank.html?run={run_id}&tab=0"], binary)
    proc = subprocess.Popen(cmd, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    deadline = time.monotonic() + 90
    while time.monotonic() < deadline and not reports.for_run(run_id) and proc.poll() is None:
        time.sleep(0.5)
    time.sleep(30)  # let background first-run work finish
    stop(proc)
    # Session files would reopen the warm-up tab next time.
    for junk in ("sessionstore.jsonlz4", "sessionstore-backups", "Default/Sessions", "Default/Current Session", "Default/Current Tabs"):
        path = os.path.join(profile, junk)
        if os.path.isdir(path):
            shutil.rmtree(path, ignore_errors=True)
        elif os.path.exists(path):
            os.remove(path)
    return profile


def run_one(name, workload, port, reports, args, run_id, template):
    make_cmd, binary = BROWSERS[name]
    page, tabs = WORKLOADS[workload]
    urls = [f"http://127.0.0.1:{port}/{page}?run={run_id}&tab={i}" for i in range(tabs)]
    profile = tempfile.mkdtemp(prefix=f"bench-{name}-")
    if template:
        shutil.copytree(template, profile, dirs_exist_ok=True, symlinks=True)
    cmd, env = make_cmd(profile, urls, binary)
    started = time.monotonic()
    proc = subprocess.Popen(cmd, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        # Wait for pages to load (or give up).
        deadline = started + args.load_timeout
        while time.monotonic() < deadline:
            loads = [r for r in reports.for_run(run_id) if r["kind"] == "load"]
            if len({r["tab"] for r in loads}) >= tabs:
                break
            if proc.poll() is not None:
                break
            time.sleep(0.25)
        loaded_at = time.monotonic()
        time.sleep(args.settle)

        samples, prev = [], snapshot(proc.pid)
        prev_t = time.monotonic()
        end = prev_t + args.sample
        while time.monotonic() < end and proc.poll() is None:
            time.sleep(1.0)
            now_t, cur = time.monotonic(), snapshot(proc.pid)
            dt = now_t - prev_t
            cpu = sum(max(0, c["cpu_ns"] - prev[p]["cpu_ns"]) for p, c in cur.items() if p in prev)
            wk = sum(max(0, c["wakeups"] - prev[p]["wakeups"]) for p, c in cur.items() if p in prev)
            samples.append({
                "footprint": sum(c["footprint"] for c in cur.values()),
                "cpu_percent": cpu / (dt * 1e9) * 100,
                "wakeups_per_sec": wk / dt,
                "processes": len(cur),
            })
            prev, prev_t = cur, now_t
    finally:
        stop(proc)
        shutil.rmtree(profile, ignore_errors=True)

    reps = reports.for_run(run_id)
    loads = {}
    for r in reps:
        if r["kind"] == "load":
            loads.setdefault(r["tab"], float(r["ms"]))
    fps = [float(r["fps"]) for r in reps if r["kind"] == "fps"]
    raw = [{k: v for k, v in r.items() if k != "at"} for r in reps]
    mb = [s["footprint"] / 2**20 for s in samples]
    return {
        "browser": name,
        "workload": workload,
        "tabs": tabs,
        "tabs_loaded": len(loads),
        "time_to_all_loaded_s": round(loaded_at - started, 2) if len(loads) >= tabs else None,
        "load_ms_median": round(statistics.median(loads.values()), 1) if loads else None,
        "memory_mb_mean": round(statistics.mean(mb), 1) if mb else None,
        "memory_mb_peak": round(max(mb), 1) if mb else None,
        "cpu_percent_mean": round(statistics.mean(s["cpu_percent"] for s in samples), 1) if samples else None,
        "wakeups_per_sec_mean": round(statistics.mean(s["wakeups_per_sec"] for s in samples)) if samples else None,
        "processes": max((s["processes"] for s in samples), default=0),
        "fps": fps[0] if fps else None,
        "samples": len(samples),
        "page_reports": raw,
    }


def version(name, binary):
    if name == "browser":
        try:
            toml = open(os.path.join(REPO, "Cargo.toml")).read()
            return "Browser " + toml.split('version = "', 1)[1].split('"', 1)[0] + " (Servo 0.8)"
        except Exception:
            return "Browser"
    plist = os.path.join(os.path.dirname(os.path.dirname(binary)), "Info.plist")
    out = subprocess.run(["defaults", "read", plist, "CFBundleShortVersionString"], capture_output=True, text=True)
    return f"{name.title()} {out.stdout.strip()}"


def fmt(v, suffix=""):
    return "—" if v is None else f"{v}{suffix}"


def markdown(meta, results):
    lines = [
        f"# Benchmark results — {meta['date']}",
        "",
        f"Machine: {meta['machine']}, macOS {meta['macos']}. "
        f"Settle {meta['settle_s']} s, sample {meta['sample_s']} s, {meta['repeat']} run(s) each (median shown). "
        f"Window {WIDTH}×{HEIGHT}. "
        + ("Warmed profiles (one throwaway launch first). " if meta.get("warm_profiles") else "Brand-new profiles. ")
        + "Local pages.",
        "",
        "Versions: " + ", ".join(meta["versions"].values()),
        "",
        "| Workload | Browser | Memory (MB) | Peak (MB) | CPU % | Wakeups/s | Procs | Loaded | All loaded (s) | Load median (ms) | FPS |",
        "|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|",
    ]
    for r in results:
        lines.append(
            f"| {r['workload']} | {r['browser']} | {fmt(r['memory_mb_mean'])} | {fmt(r['memory_mb_peak'])} | "
            f"{fmt(r['cpu_percent_mean'])} | {fmt(r['wakeups_per_sec_mean'])} | {r['processes']} | "
            f"{r['tabs_loaded']}/{r['tabs']} | {fmt(r['time_to_all_loaded_s'])} | {fmt(r['load_ms_median'])} | {fmt(r['fps'])} |"
        )
    lines += [
        "",
        "Memory is the summed physical footprint of every process the browser started. "
        "CPU is percent of one core. Wakeups/s is an energy proxy. Load median is navigation start to "
        "the load event, as reported by the page.",
    ]
    return "\n".join(lines) + "\n"


def median_result(runs):
    runs = [dict(r, page_reports=None) if i else r for i, r in enumerate(runs)]
    if len(runs) == 1:
        return runs[0]
    out = dict(runs[0])
    for k, v in runs[0].items():
        if isinstance(v, (int, float)) and not isinstance(v, bool):
            vals = [r[k] for r in runs if r[k] is not None]
            out[k] = round(statistics.median(vals), 1) if vals else None
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--browsers", default="browser,brave,firefox")
    ap.add_argument("--workloads", default=",".join(WORKLOADS))
    ap.add_argument("--settle", type=float, default=15)
    ap.add_argument("--sample", type=float, default=30)
    ap.add_argument("--load-timeout", type=float, default=90)
    ap.add_argument("--repeat", type=int, default=1)
    ap.add_argument("--browser-bin", help="path to our browser binary (default target/release/browser)")
    ap.add_argument("--no-warm", action="store_true", help="measure first launch on a brand-new profile")
    args = ap.parse_args()

    if args.browser_bin:
        BROWSERS["browser"] = (browser_cmd, args.browser_bin)
    names = [b for b in args.browsers.split(",") if b]
    workloads = [w for w in args.workloads.split(",") if w]
    for n in names:
        if n not in BROWSERS or not os.path.exists(BROWSERS[n][1]):
            sys.exit(f"browser {n!r} not found")
    for w in workloads:
        if w not in WORKLOADS:
            sys.exit(f"unknown workload {w!r}; choose from {', '.join(WORKLOADS)}")

    reports = Reports()
    server = serve(reports)
    port = server.server_address[1]

    templates = {}
    if not args.no_warm:
        for name in names:
            print(f"warming {name} profile …", flush=True)
            templates[name] = warm_profile(name, port, reports)

    results, n = [], 0
    for workload in workloads:
        for name in names:
            runs = []
            for rep in range(args.repeat):
                n += 1
                run_id = f"{n}-{name}-{workload}"
                print(f"[{n}] {name:8} {workload:9} run {rep + 1}/{args.repeat} …", end="", flush=True)
                r = run_one(name, workload, port, reports, args, run_id, templates.get(name))
                runs.append(r)
                print(f" {fmt(r['memory_mb_mean'])} MB, {fmt(r['cpu_percent_mean'])}% CPU, "
                      f"{r['tabs_loaded']}/{r['tabs']} loaded" + (f", {r['fps']} fps" if r["fps"] else ""))
                time.sleep(3)  # let the system calm down between runs
            results.append(median_result(runs))
    server.shutdown()
    for t in templates.values():
        shutil.rmtree(t, ignore_errors=True)

    mac = subprocess.run(["sw_vers", "-productVersion"], capture_output=True, text=True).stdout.strip()
    cpu = subprocess.run(["sysctl", "-n", "machdep.cpu.brand_string"], capture_output=True, text=True).stdout.strip()
    mem = int(subprocess.run(["sysctl", "-n", "hw.memsize"], capture_output=True, text=True).stdout) // 2**30
    meta = {
        "date": datetime.datetime.now().strftime("%Y-%m-%d %H:%M"),
        "machine": f"{cpu} ({platform.machine()}), {mem} GB",
        "macos": mac,
        "settle_s": args.settle,
        "sample_s": args.sample,
        "repeat": args.repeat,
        "warm_profiles": not args.no_warm,
        "versions": {n: version(n, BROWSERS[n][1]) for n in names},
    }
    stamp = datetime.datetime.now().strftime("%Y%m%d-%H%M")
    base = os.path.join(ROOT, "results", stamp)
    with open(base + ".json", "w") as f:
        json.dump({"meta": meta, "results": results}, f, indent=2)
    md = markdown(meta, results)
    with open(base + ".md", "w") as f:
        f.write(md)
    print("\n" + md)
    print(f"Saved {base}.json and .md")


if __name__ == "__main__":
    main()
