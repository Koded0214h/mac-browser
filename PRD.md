# PRD: Lightweight Developer Browser

**Project name:** Browser
**Version:** 0.1.0  
**Status:** Proposed  
**Platform:** macOS (Intel x86_64)  
**Language:** Rust  
**Browser engine:** Servo  
**License:** To be determined

---

## 1. Product Overview

A lightweight, performance-oriented desktop browser designed primarily for software developers.

The browser aims to provide a fast, resource-efficient browsing experience while offering native developer tools for monitoring resource consumption, inspecting network activity and understanding browser rendering performance.

Unlike conventional browsers that prioritize general-purpose functionality and extensive extension ecosystems, this product prioritizes:

- Low memory consumption.
- Low CPU utilization.
- Efficient battery consumption.
- Hardware-accelerated graphics.
- Developer productivity.
- Transparency into resource usage.

The browser will use Servo as its underlying rendering engine, with a custom Rust-based desktop application layer.

## 2. Problem Statement

Modern browsers have become increasingly resource-intensive.

Developers frequently operate browsers alongside IDEs, terminals, databases, containers and other development tools.

High browser memory consumption and background activity can negatively affect system responsiveness, battery life and overall productivity.

Existing developer tools provide substantial visibility into website behaviour but generally do not make browser-wide resource management their central focus.

We want to explore whether a browser built around Servo can offer a more efficient alternative.

## 3. Product Goals

### Primary goals

1. Provide a lightweight browsing experience.
2. Minimize unnecessary background resource consumption.
3. Maintain responsive rendering for graphics-intensive websites.
4. Provide native resource monitoring.
5. Offer useful development-oriented inspection tools.
6. Support multiple tabs and browsing sessions.

### Secondary goals

- Minimal, distraction-free interface.
- Keyboard-driven navigation.
- Customizable resource management policies.
- Cross-platform architecture that allows future Linux and Windows support.

### Non-goals

The initial release will not attempt to:

- Reimplement a browser engine.
- Support Chrome extensions.
- Match Chrome DevTools feature-for-feature.
- Support every DRM-protected streaming platform.
- Provide cloud synchronization.
- Build an integrated password manager.
- Implement an AI assistant.
- Replace every capability of mature commercial browsers.

## 4. Target Users

**Primary:** Software developers who frequently work with multiple browser tabs and development environments.

**Secondary:** Power users interested in resource efficiency, graphics performance and browser internals.

## 5. Technical Architecture

| Component | Technology |
|---|---|
| Core language | Rust |
| Browser engine | Servo |
| Desktop UI | egui |
| Window management | winit |
| Rendering | WebRender |
| JavaScript | SpiderMonkey |
| Persistent storage | SQLite |
| Build tooling | Cargo / Servo mach |

### Application modules

**Browser Core**
- Engine initialization.
- WebView lifecycle.
- Navigation.
- Event-loop integration.

**Tab Manager**
- Tab creation and removal.
- Active-tab management.
- Tab metadata.
- Navigation history.

**Resource Manager**
- Resource sampling.
- Tab activity tracking.
- Background throttling.
- Memory reclamation.
- Tab suspension and restoration.

**Developer Tools**
- Resource dashboard.
- Network inspector.
- Performance monitor.
- Graphics diagnostics.
- Console output.

**Storage**
- Browsing history.
- Bookmarks.
- Preferences.
- Session restoration.

## 6. Functional Requirements

### FR-01: Browser Navigation

The application must support:
- URL navigation.
- Search queries from the address bar.
- Back and forward navigation.
- Reload and stop.
- URL validation.
- External link navigation.

### FR-02: Tab Management

Users must be able to:
- Open new tabs.
- Close tabs.
- Switch between tabs.
- Reorder tabs.
- Restore recently closed tabs.
- Restore the previous browsing session.

### FR-03: Resource Management

The browser must:
- Monitor memory consumption.
- Monitor CPU utilization.
- Track tab activity.
- Identify inactive tabs.
- Apply configurable background resource policies.
- Release resources when tabs are discarded.
- Restore discarded tabs when requested.

### FR-04: Developer Dashboard

The browser must provide a native dashboard containing:

**System metrics**
- Total browser memory.
- CPU consumption.
- Energy usage where available.
- Active tab count.
- Background tab count.

**Tab metrics**
- Memory consumption where measurable.
- Activity state.
- CPU usage where attributable.
- Resource loading status.

**Graphics**
- Available rendering backend.
- WebGL support.
- WebGPU availability.
- Frame timing where measurable.

### FR-05: Network Inspector

Users should be able to:
- View outgoing requests.
- Inspect request URLs.
- Inspect HTTP methods and status codes.
- View request timing.
- View transferred data sizes where available.
- Filter requests by resource category.

### FR-06: Graphics Performance

The browser must:
- Use GPU acceleration where supported.
- Support WebGL workloads.
- Expose WebGPU availability.
- Avoid unnecessary rendering of inactive views where supported.
- Handle graphics failures gracefully.

### FR-07: User Preferences

Users should be able to configure:
- Memory-saving behaviour.
- Background tab policies.
- Default search engine.
- Homepage.
- Theme.
- Startup behaviour.

## 7. Non-functional Requirements

### Performance

Performance must be measured against Brave and Firefox on identical hardware.

The browser should aim for:
- Lower memory consumption in representative multi-tab workloads.
- Reduced unnecessary background CPU activity.
- Responsive page rendering.
- Low idle resource consumption.

These are targets to validate, not assumed properties of Servo.

### Reliability

- Navigation failures must not crash the entire application.
- Closing tabs must release associated resources.
- Session restoration must handle invalid or unavailable URLs.
- Graphics failures must not corrupt application state.

### Security

- Enforce HTTPS certificate validation.
- Respect browser-origin security boundaries.
- Implement permission prompts.
- Protect persistent browsing data.
- Evaluate and enable appropriate engine sandboxing.
- Avoid exposing privileged browser APIs to untrusted web content.

### Maintainability

- Modular Rust codebase.
- Clear boundaries between application and engine.
- Automated testing.
- Reproducible builds.
- Documented performance benchmarks.

## 8. MVP Scope

The first usable release should contain:

1. Native browser window.
2. Address bar.
3. Back/forward/reload.
4. Multiple tabs.
5. Basic browsing history.
6. Resource monitoring dashboard.
7. Basic background-tab management.
8. WebGL rendering support.
9. Persistent browser preferences.

Everything else is secondary.

## 9. Development Roadmap

### Milestone 1: Engine Integration
- Build Servo on macOS Intel.
- Run servoshell.
- Understand the WebView API.
- Create a minimal custom browser window.
- Verify rendering and navigation.

### Milestone 2: Browser Foundation
- Implement navigation.
- Implement tab management.
- Implement browser keyboard shortcuts.
- Add persistent history and preferences.

### Milestone 3: Resource Management
- Implement system resource sampling.
- Implement tab activity tracking.
- Add background policies.
- Implement safe tab discard and restoration.

### Milestone 4: Developer Experience
- Add resource dashboard.
- Add network inspector.
- Add graphics diagnostics.
- Add performance monitoring.

### Milestone 5: Benchmarking
- Establish repeatable benchmarks.
- Compare against Brave and Firefox.
- Investigate memory and CPU bottlenecks.
- Optimize background behaviour.

### Milestone 6: Alpha Release
- Fix compatibility issues.
- Improve stability.
- Document known limitations.
- Produce macOS Intel release builds.

## 10. Success Metrics

The project will be evaluated using:

| Metric | Measurement |
|---|---|
| Idle memory | Browser RAM with no active pages |
| Tab memory | Incremental memory per loaded tab |
| Peak memory | Maximum RAM under workload |
| CPU usage | Average and peak utilization |
| Battery efficiency | Energy consumption over a fixed workload |
| Navigation | Time to interactive |
| Rendering | Frame stability under graphics workloads |
| Reliability | Crashes and failed restorations |

The primary success criterion is demonstrating measurable resource-efficiency improvements without unacceptable compromises in web compatibility or rendering performance.

## 11. Risks and Constraints

- Servo's web compatibility is still evolving.
- Video streaming and DRM support may be limited.
- WebGPU support is experimental.
- Native integration requires handling low-level rendering and event-loop APIs.
- Intel GPU drivers may introduce graphics-specific limitations.
- Memory attribution per tab may require additional instrumentation.
- Browser security and sandboxing must be validated before public release.

## 12. Definition of Done

The MVP is considered complete when:

- The application launches independently of servoshell.
- Users can browse websites.
- Multiple tabs work.
- Navigation history persists.
- Resource monitoring works.
- Background-tab policies work safely.
- Graphics-intensive test pages render correctly.
- Performance benchmarks are reproducible.
- The application can be packaged and installed on macOS Intel.

---

**Product principle:**

Build a browser that respects the machine it runs on.

Performance should not be an afterthought. It should be a core product feature.
