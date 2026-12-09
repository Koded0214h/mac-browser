//! Web-compatibility shims for gaps in Servo.
//!
//! Each shim installs itself only when the engine lacks the API, so it switches
//! itself off once Servo implements the real thing. Keep this list short and
//! documented: every entry is a workaround for a missing engine feature.

use std::rc::Rc;

use servo::{Servo, UserContentManager, UserScript};

/// Web Animations: as of Servo 0.8, `element.animate()` returns a stub
/// `Animation` with no `cancel()`, `finished`, `playState` or events, and
/// `getAnimations()` doesn't exist. Pages that sequence work on
/// `animation.finished` or call `getAnimations().forEach(a => a.cancel())`
/// throw and break.
///
/// While the native Animation is a stub, the shim replaces `animate()` with
/// a "reduced motion" stand-in. There's no visible interpolation; the
/// animation finishes after its timing (delay + duration × iterations), applies
/// its last keyframe if `fill` is forwards/both, fires `finish`, and resolves
/// `finished`. `cancel()` rejects `finished` with an AbortError, as the spec
/// requires. Page logic keeps working and the end states are correct.
///
/// If Servo implements a working Animation but still lacks `getAnimations()`,
/// only the tracking part is installed.
const WEB_ANIMATIONS_SHIM: &str = r#"
(() => {
  const proto = globalThis.Element && Element.prototype;
  if (!proto) return;
  const running = new WeakMap();
  const track = (el, a) => {
    let set = running.get(el);
    if (!set) { set = new Set(); running.set(el, set); }
    set.add(a);
  };
  const untrack = (el, a) => { const s = running.get(el); if (s) s.delete(a); };

  const nativeAnimation = globalThis.Animation && Animation.prototype;
  const nativeWorks = nativeAnimation && typeof nativeAnimation.cancel === "function" && "finished" in nativeAnimation;

  if (!nativeWorks) {
    const finalFrame = (kf) => {
      if (Array.isArray(kf)) return kf.length ? kf[kf.length - 1] : {};
      const out = {};
      if (kf && typeof kf === "object") {
        for (const [k, v] of Object.entries(kf)) out[k] = Array.isArray(v) ? v[v.length - 1] : v;
      }
      return out;
    };
    const applyFrame = (el, frame) => {
      for (const [k, v] of Object.entries(frame || {})) {
        if (k === "offset" || k === "easing" || k === "composite") continue;
        try {
          if (k.startsWith("--")) el.style.setProperty(k, String(v));
          else el.style[k] = v;
        } catch (_) {}
      }
    };

    class ShimAnimation extends EventTarget {
      constructor(el, keyframes, options) {
        super();
        const o = typeof options === "number" ? { duration: options } : (options || {});
        this.id = o.id || "";
        this.effect = null;
        this.timeline = (globalThis.document && document.timeline) || null;
        this.playbackRate = 1;
        this.onfinish = null;
        this.oncancel = null;
        this.onremove = null;
        this.playState = "running";
        this._el = el;
        this._keyframes = keyframes;
        this._fill = o.fill;
        this._pseudo = o.pseudoElement;
        this.ready = Promise.resolve(this);
        this.finished = new Promise((resolve, reject) => { this._resolve = resolve; this._reject = reject; });
        this.finished.catch(() => {}); // An unobserved cancel isn't an error.
        const iterations = o.iterations === undefined ? 1 : Number(o.iterations);
        if (iterations === Infinity) return; // Runs until cancelled.
        const ms = (Number(o.delay) || 0) + (Number(o.duration) || 0) * (iterations || 0) + (Number(o.endDelay) || 0);
        this._timer = setTimeout(() => this.finish(), Math.max(0, ms));
      }
      finish() {
        if (this.playState === "finished" || this.playState === "idle") return;
        clearTimeout(this._timer);
        this.playState = "finished";
        if (!this._pseudo && (this._fill === "forwards" || this._fill === "both")) {
          applyFrame(this._el, finalFrame(this._keyframes));
        }
        untrack(this._el, this);
        const ev = new Event("finish");
        this.dispatchEvent(ev);
        if (typeof this.onfinish === "function") this.onfinish.call(this, ev);
        this._resolve(this);
      }
      cancel() {
        if (this.playState === "idle") return;
        clearTimeout(this._timer);
        this.playState = "idle";
        untrack(this._el, this);
        const ev = new Event("cancel");
        this.dispatchEvent(ev);
        if (typeof this.oncancel === "function") this.oncancel.call(this, ev);
        this._reject(new DOMException("The animation was cancelled.", "AbortError"));
      }
      commitStyles() { if (!this._pseudo) applyFrame(this._el, finalFrame(this._keyframes)); }
      play() {}
      pause() {}
      reverse() {}
      persist() {}
      updatePlaybackRate(rate) { this.playbackRate = rate; }
    }

    Object.defineProperty(proto, "animate", {
      configurable: true, writable: true,
      value: function (keyframes, options) {
        const a = new ShimAnimation(this, keyframes, options);
        if (a.playState === "running") track(this, a);
        return a;
      },
    });
  } else if (typeof proto.animate === "function" && typeof proto.getAnimations !== "function") {
    const animate = proto.animate;
    Object.defineProperty(proto, "animate", {
      configurable: true, writable: true,
      value: function (...args) {
        const a = animate.apply(this, args);
        track(this, a);
        const forget = () => untrack(this, a);
        try { a.addEventListener("finish", forget); a.addEventListener("cancel", forget); } catch (_) {}
        return a;
      },
    });
  }

  if (typeof proto.getAnimations !== "function") {
    Object.defineProperty(proto, "getAnimations", {
      configurable: true, writable: true,
      value: function () { return [...(running.get(this) || [])]; },
    });
  }
  if (globalThis.Document && typeof Document.prototype.getAnimations !== "function") {
    Object.defineProperty(Document.prototype, "getAnimations", {
      configurable: true, writable: true, value: function () { return []; },
    });
  }
})();
"#;

/// `SVGGraphicsElement.getBBox()`: not implemented in Servo 0.8. Pages call it
/// to measure shapes, and also just to force a reflow (e.g. to restart a CSS
/// animation). The shim computes the box from the basic shapes' geometry
/// attributes and falls back to the element's client rect for everything else.
/// Transforms and text metrics aren't handled; it's an approximation.
const SVG_GETBBOX_SHIM: &str = r#"
(() => {
  const proto = (globalThis.SVGGraphicsElement && SVGGraphicsElement.prototype)
    || (globalThis.SVGElement && SVGElement.prototype);
  if (!proto || typeof proto.getBBox === "function") return;
  const rect = (x, y, w, h) => (typeof DOMRect === "function")
    ? new DOMRect(x, y, w, h)
    : { x, y, width: w, height: h, top: y, left: x, right: x + w, bottom: y + h };
  Object.defineProperty(proto, "getBBox", {
    configurable: true, writable: true,
    value: function () {
      const n = (a) => parseFloat(this.getAttribute(a)) || 0;
      switch (this.localName) {
        case "rect": case "image": case "use": case "foreignObject": case "svg":
          return rect(n("x"), n("y"), n("width"), n("height"));
        case "circle": { const r = n("r"); return rect(n("cx") - r, n("cy") - r, 2 * r, 2 * r); }
        case "ellipse": { const rx = n("rx"), ry = n("ry"); return rect(n("cx") - rx, n("cy") - ry, 2 * rx, 2 * ry); }
        case "line": {
          const x1 = n("x1"), y1 = n("y1"), x2 = n("x2"), y2 = n("y2");
          return rect(Math.min(x1, x2), Math.min(y1, y2), Math.abs(x2 - x1), Math.abs(y2 - y1));
        }
        default: {
          const r = this.getBoundingClientRect ? this.getBoundingClientRect() : { width: 0, height: 0 };
          return rect(0, 0, r.width || 0, r.height || 0);
        }
      }
    },
  });
})();
"#;

/// The default Resource Timing buffer keeps only 250 entries; raise it so
/// the Network tab sees every request on big pages.
const RESOURCE_TIMING_BUFFER: &str =
    "try { performance.setResourceTimingBufferSize(5000); } catch (e) {}";

pub fn content_manager(servo: &Servo) -> Rc<UserContentManager> {
    let manager = Rc::new(UserContentManager::new(servo));
    for script in [WEB_ANIMATIONS_SHIM, SVG_GETBBOX_SHIM, RESOURCE_TIMING_BUFFER] {
        manager.add_script(Rc::new(UserScript::new(script.to_owned(), None)));
    }
    manager
}
