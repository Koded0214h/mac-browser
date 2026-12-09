//! Servo engine preferences.
//!
//! Servo leaves a number of implemented web features behind preferences that
//! default to off. Real sites depend on several of them (an uncaught
//! `IntersectionObserver is not defined` will kill a whole SPA bundle), so we
//! enable a curated set. Features that are clearly incomplete, or that need
//! permission UI we don't have yet (notifications, geolocation, service
//! workers, WebXR, WebRTC), stay off.

use servo::Preferences;

pub fn engine_preferences() -> Preferences {
    let mut p = Preferences::default();

    // DOM APIs commonly used by modern sites and frameworks.
    p.dom_intersection_observer_enabled = true;
    p.dom_fontface_enabled = true;
    p.dom_adoptedstylesheet_enabled = true;
    p.dom_indexeddb_enabled = true;
    p.dom_web_animations_enabled = true;
    p.dom_async_clipboard_enabled = true;
    p.dom_exec_command_enabled = true;
    p.dom_offscreen_canvas_enabled = true;
    p.dom_visual_viewport_enabled = true;
    p.dom_cookiestore_enabled = true;
    p.dom_permissions_enabled = true;

    // Graphics. Current three.js (and most WebGL frameworks) require WebGL2;
    // without it they fail with "unable to create webgl context".
    p.dom_webgl2_enabled = true;
    // The PRD asks us to expose WebGPU availability.
    p.dom_webgpu_enabled = true;

    // Layout / CSS.
    p.layout_css_container_queries_enabled = true;
    p.layout_css_columns_enabled = true;
    p.layout_css_backdrop_filter_enabled = true;
    p.layout_css_font_variations_enabled = true;
    p.viewport_meta_enabled = true;
    p.mathml_core_enabled = true;

    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intersection_observer_is_enabled() {
        assert!(engine_preferences().dom_intersection_observer_enabled);
        assert!(engine_preferences().dom_webgl2_enabled);
        // Things that need permission UI stay off for now.
        assert!(!engine_preferences().dom_notification_enabled);
        assert!(!engine_preferences().dom_geolocation_enabled);
        assert!(!engine_preferences().dom_serviceworker_enabled);
    }
}
