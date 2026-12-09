// Tells the benchmark harness when this page finished loading.
// Load time = time from navigation start to the load event.
function report(kind, extra) {
  const params = new URLSearchParams(location.search);
  const q = new URLSearchParams(Object.assign({
    kind: kind,
    run: params.get("run") || "",
    tab: params.get("tab") || "0",
  }, extra));
  fetch("/report?" + q.toString()).catch(() => {});
}

window.addEventListener("load", () => {
  // Wait a tick so loadEventEnd has a value.
  setTimeout(() => report("load", { ms: performance.now().toFixed(1) }), 0);
});
