//! Network log for the DevTools Network tab (PRD FR-05).
//!
//! Two sources are combined:
//! - Servo's `load_web_resource` hook reports every HTTP request (method,
//!   URL, type, request headers) as it starts.
//! - The page's Resource Timing entries (`performance.getEntries...`) give
//!   timing phases, protocol and sizes; they are read from the active tab
//!   while the Network tab is open and matched to requests by URL.
//!
//! Servo's embedding API doesn't expose response status codes or response
//! headers yet, so those columns aren't shown.

use std::collections::{HashMap, VecDeque};

const CAPACITY: usize = 3000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Document,
    Script,
    Style,
    Image,
    Font,
    Media,
    Fetch,
    Other,
}

impl Kind {
    pub const ALL: [Kind; 8] = [
        Kind::Document,
        Kind::Script,
        Kind::Style,
        Kind::Image,
        Kind::Font,
        Kind::Media,
        Kind::Fetch,
        Kind::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Document => "Doc",
            Kind::Script => "JS",
            Kind::Style => "CSS",
            Kind::Image => "Img",
            Kind::Font => "Font",
            Kind::Media => "Media",
            Kind::Fetch => "Fetch/XHR",
            Kind::Other => "Other",
        }
    }

    /// From the fetch "destination" (Servo's `Destination` Debug name).
    pub fn from_destination(name: &str) -> Kind {
        match name.to_ascii_lowercase().as_str() {
            "document" | "iframe" | "frame" | "embed" | "object" => Kind::Document,
            "script" | "worker" | "sharedworker" | "serviceworker" | "audioworklet" | "paintworklet" => {
                Kind::Script
            },
            "style" | "xslt" => Kind::Style,
            "image" => Kind::Image,
            "font" => Kind::Font,
            "audio" | "video" | "track" => Kind::Media,
            // fetch() and XMLHttpRequest have no destination.
            "none" | "json" | "text" => Kind::Fetch,
            _ => Kind::Other,
        }
    }
}

/// Timing for one request, in milliseconds relative to the page's time origin.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Timing {
    pub start_ms: f64,
    pub duration_ms: f64,
    pub protocol: String,
    pub initiator: String,
    /// Bytes over the network (0 when served from cache or cross-origin
    /// without Timing-Allow-Origin).
    pub transfer: u64,
    pub encoded: u64,
    pub decoded: u64,
    pub dns_ms: Option<f64>,
    pub connect_ms: Option<f64>,
    pub tls_ms: Option<f64>,
    /// Time to first byte after the request was sent.
    pub wait_ms: Option<f64>,
    pub download_ms: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct Request {
    pub id: u64,
    pub tab: u64,
    pub method: String,
    pub url: String,
    pub kind: Kind,
    pub main_frame: bool,
    /// Request headers, with credentials redacted.
    pub headers: Vec<(String, String)>,
    pub timing: Option<Timing>,
}

impl Request {
    /// Last path segment (or host) for the Name column.
    pub fn short_name(&self) -> String {
        let Ok(url) = url::Url::parse(&self.url) else { return self.url.clone() };
        let last = url.path_segments().and_then(|mut s| s.next_back()).unwrap_or("");
        let mut name = if last.is_empty() { url.host_str().unwrap_or("").to_owned() } else { last.to_owned() };
        if let Some(q) = url.query() {
            name.push('?');
            name.push_str(q);
        }
        name
    }
}

/// Header values never shown in the UI.
const REDACTED_HEADERS: [&str; 4] = ["cookie", "authorization", "proxy-authorization", "x-api-key"];

pub fn redact(name: &str, value: &str) -> String {
    if REDACTED_HEADERS.contains(&name.to_ascii_lowercase().as_str()) {
        "‹redacted›".to_owned()
    } else {
        value.to_owned()
    }
}

#[derive(Default)]
pub struct NetworkLog {
    requests: VecDeque<Request>,
    next_id: u64,
    /// Keep requests across page navigations.
    pub preserve: bool,
    /// Resource Timing entries already read, per tab.
    cursors: HashMap<u64, usize>,
}

impl NetworkLog {
    pub fn on_request(
        &mut self,
        tab: u64,
        method: String,
        url: String,
        kind: Kind,
        main_frame: bool,
        is_redirect: bool,
        headers: Vec<(String, String)>,
    ) {
        // A new top-level page starts a fresh log for the tab, and a fresh
        // Resource Timing buffer in the page.
        if main_frame && !is_redirect {
            if !self.preserve {
                self.clear(tab);
            }
            self.cursors.insert(tab, 0);
        }
        if self.requests.len() == CAPACITY {
            self.requests.pop_front();
        }
        self.next_id += 1;
        self.requests.push_back(Request {
            id: self.next_id,
            tab,
            method,
            url,
            kind,
            main_frame,
            headers,
            timing: None,
        });
    }

    pub fn cursor(&self, tab: u64) -> usize {
        self.cursors.get(&tab).copied().unwrap_or(0)
    }

    /// Attach Resource Timing entries (read from `cursor(tab)` onwards) to
    /// the matching requests. Entries with no recorded request (e.g. made
    /// before the log existed) are added on their own.
    pub fn apply_timings(&mut self, tab: u64, entries: Vec<(String, Timing)>) {
        *self.cursors.entry(tab).or_insert(0) += entries.len();
        for (url, timing) in entries {
            let slot = self
                .requests
                .iter_mut()
                .find(|r| r.tab == tab && r.timing.is_none() && r.url == url);
            match slot {
                Some(request) => {
                    if matches!(timing.initiator.as_str(), "fetch" | "xmlhttprequest") {
                        request.kind = Kind::Fetch;
                    }
                    request.timing = Some(timing);
                },
                None => {
                    let kind = match timing.initiator.as_str() {
                        "navigation" => Kind::Document,
                        "script" => Kind::Script,
                        "link" | "css" => Kind::Style,
                        "img" | "image" => Kind::Image,
                        "fetch" | "xmlhttprequest" | "beacon" => Kind::Fetch,
                        "video" | "audio" => Kind::Media,
                        _ => Kind::Other,
                    };
                    if self.requests.len() == CAPACITY {
                        self.requests.pop_front();
                    }
                    self.next_id += 1;
                    self.requests.push_back(Request {
                        id: self.next_id,
                        tab,
                        method: "GET".into(),
                        main_frame: kind == Kind::Document,
                        url,
                        kind,
                        headers: Vec::new(),
                        timing: Some(timing),
                    });
                },
            }
        }
    }

    pub fn for_tab(&self, tab: u64) -> impl Iterator<Item = &Request> + '_ {
        self.requests.iter().filter(move |r| r.tab == tab)
    }

    pub fn clear(&mut self, tab: u64) {
        self.requests.retain(|r| r.tab != tab);
    }

    pub fn forget_tab(&mut self, tab: u64) {
        self.clear(tab);
        self.cursors.remove(&tab);
    }
}

/// JavaScript that returns the page's navigation + resource timing entries
/// from index `cursor` on, as a compact JSON array of arrays.
pub fn timing_script(cursor: usize) -> String {
    format!(
        "(() => {{ const p = performance; \
         const es = p.getEntriesByType('navigation').concat(p.getEntriesByType('resource')); \
         return JSON.stringify(es.slice({cursor}).map(e => [e.name, e.initiatorType || 'navigation', \
         e.nextHopProtocol || '', e.startTime, e.duration, e.transferSize || 0, e.encodedBodySize || 0, \
         e.decodedBodySize || 0, e.domainLookupStart, e.domainLookupEnd, e.connectStart, e.connectEnd, \
         e.secureConnectionStart, e.requestStart, e.responseStart, e.responseEnd])); }})()"
    )
}

/// Parse `timing_script`'s output.
pub fn parse_timings(json: &str) -> Vec<(String, Timing)> {
    let Ok(serde_json::Value::Array(rows)) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|row| {
            let row = row.as_array()?;
            let s = |i: usize| row.get(i).and_then(|v| v.as_str()).unwrap_or("").to_owned();
            let n = |i: usize| row.get(i).and_then(|v| v.as_f64()).unwrap_or(0.0);
            // A phase is only meaningful when both ends were recorded.
            let span = |a: f64, b: f64| (a > 0.0 && b >= a).then(|| b - a);
            let (dns_a, dns_b, con_a, con_b, tls_a) = (n(8), n(9), n(10), n(11), n(12));
            let (req, res_start, res_end) = (n(13), n(14), n(15));
            let timing = Timing {
                start_ms: n(3),
                duration_ms: n(4),
                protocol: s(2),
                initiator: s(1),
                transfer: n(5) as u64,
                encoded: n(6) as u64,
                decoded: n(7) as u64,
                dns_ms: span(dns_a, dns_b),
                connect_ms: span(con_a, con_b),
                tls_ms: span(tls_a, con_b),
                wait_ms: span(req, res_start),
                download_ms: span(res_start, res_end),
            };
            Some((s(0), timing))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_from_destination() {
        assert_eq!(Kind::from_destination("Document"), Kind::Document);
        assert_eq!(Kind::from_destination("Script"), Kind::Script);
        assert_eq!(Kind::from_destination("None"), Kind::Fetch);
        assert_eq!(Kind::from_destination("Manifest"), Kind::Other);
    }

    #[test]
    fn navigation_clears_unless_preserved() {
        let mut log = NetworkLog::default();
        let req = |log: &mut NetworkLog, url: &str, main: bool| {
            log.on_request(1, "GET".into(), url.into(), Kind::Other, main, false, vec![]);
        };
        req(&mut log, "https://a/", true);
        req(&mut log, "https://a/x.js", false);
        assert_eq!(log.for_tab(1).count(), 2);
        req(&mut log, "https://b/", true);
        assert_eq!(log.for_tab(1).count(), 1);
        log.preserve = true;
        req(&mut log, "https://c/", true);
        assert_eq!(log.for_tab(1).count(), 2);
    }

    #[test]
    fn timings_match_by_url_and_parse() {
        let mut log = NetworkLog::default();
        log.on_request(1, "GET".into(), "https://a/".into(), Kind::Document, true, false, vec![]);
        log.on_request(1, "GET".into(), "https://a/app.js".into(), Kind::Script, false, false, vec![]);
        let json = r#"[["https://a/","navigation","h2",0,120,5000,4800,9000,1,3,3,10,5,10,60,120],
                       ["https://a/app.js","script","h2",130,40,0,0,0,0,0,0,0,0,130,150,170],
                       ["https://cdn/x.png","img","",200,10,100,100,100,0,0,0,0,0,0,0,0]]"#;
        let entries = parse_timings(json);
        assert_eq!(entries.len(), 3);
        let nav = &entries[0].1;
        assert_eq!(nav.dns_ms, Some(2.0));
        assert_eq!(nav.tls_ms, Some(5.0));
        assert_eq!(nav.wait_ms, Some(50.0));
        assert_eq!(nav.download_ms, Some(60.0));
        log.apply_timings(1, entries);
        assert_eq!(log.cursor(1), 3);
        let all: Vec<_> = log.for_tab(1).collect();
        assert_eq!(all.len(), 3, "unmatched entry is added");
        assert!(all.iter().all(|r| r.timing.is_some()));
        assert_eq!(all[2].kind, Kind::Image);
    }

    #[test]
    fn credentials_are_redacted() {
        assert_eq!(redact("Cookie", "a=b"), "‹redacted›");
        assert_eq!(redact("Accept", "text/html"), "text/html");
    }
}
