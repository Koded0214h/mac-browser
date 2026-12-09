//! Turning user input into a URL to load.
//!
//! Used for the command-line start URL and the address bar.

use url::Url;

pub const DEFAULT_START_URL: &str = "https://servo.org";
pub const DEFAULT_SEARCH_URL: &str = "https://www.google.com/search";

/// Interpret free-form input as a URL, falling back to a Google search.
pub fn resolve_input(input: &str) -> Url {
    resolve_input_with(input, DEFAULT_SEARCH_URL)
}

/// Interpret free-form input as a URL, falling back to a search on
/// `search` (a URL that takes the query as `q`).
pub fn resolve_input_with(input: &str, search: &str) -> Url {
    let input = input.trim();
    if input.is_empty() {
        return Url::parse(DEFAULT_START_URL).expect("valid constant URL");
    }

    // Already a URL with a scheme we can handle.
    if let Ok(url) = Url::parse(input) {
        if matches!(url.scheme(), "http" | "https" | "file" | "about" | "data") {
            return url;
        }
    }

    // An existing local path.
    let path = std::path::Path::new(input);
    if path.is_absolute() && path.exists() {
        if let Ok(url) = Url::from_file_path(path) {
            return url;
        }
    }

    // Looks like a host: no whitespace, and has a dot, a port, or is localhost.
    if !input.contains(char::is_whitespace) && looks_like_host(input) {
        let scheme = if is_local_host(input) { "http" } else { "https" };
        if let Ok(url) = Url::parse(&format!("{scheme}://{input}")) {
            return url;
        }
    }

    search_url(input, search)
}

fn looks_like_host(input: &str) -> bool {
    let host = input.split(['/', '?', '#']).next().unwrap_or("");
    let host_no_port = host.rsplit_once(':').map_or(host, |(h, _)| h);
    host_no_port == "localhost"
        || (host_no_port.contains('.') && !host_no_port.starts_with('.') && !host_no_port.ends_with('.'))
        || host.contains(':')
}

fn is_local_host(input: &str) -> bool {
    let host = input.split(['/', ':', '?', '#']).next().unwrap_or("");
    host == "localhost" || host.starts_with("127.") || host == "0.0.0.0"
}

fn search_url(query: &str, search: &str) -> Url {
    let mut url = Url::parse(search)
        .or_else(|_| Url::parse(DEFAULT_SEARCH_URL))
        .expect("valid constant URL");
    url.query_pairs_mut().clear().append_pair("q", query);
    url
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_urls_pass_through() {
        assert_eq!(resolve_input("https://example.com/a?b=c").as_str(), "https://example.com/a?b=c");
        assert_eq!(resolve_input("http://example.com").as_str(), "http://example.com/");
        assert_eq!(resolve_input("about:blank").as_str(), "about:blank");
    }

    #[test]
    fn bare_hosts_get_https() {
        assert_eq!(resolve_input("example.com").as_str(), "https://example.com/");
        assert_eq!(resolve_input("servo.org/blog").as_str(), "https://servo.org/blog");
    }

    #[test]
    fn local_hosts_get_http() {
        assert_eq!(resolve_input("localhost:3000").as_str(), "http://localhost:3000/");
        assert_eq!(resolve_input("127.0.0.1:8080/x").as_str(), "http://127.0.0.1:8080/x");
    }

    #[test]
    fn everything_else_is_a_search() {
        let url = resolve_input("rust servo embedding");
        assert_eq!(url.host_str(), Some("www.google.com"));
        assert_eq!(url.path(), "/search");
        assert_eq!(url.query(), Some("q=rust+servo+embedding"));
        assert_eq!(resolve_input("hello").host_str(), Some("www.google.com"));
        let ddg = resolve_input_with("hello world", "https://duckduckgo.com/");
        assert_eq!(ddg.as_str(), "https://duckduckgo.com/?q=hello+world");
        assert_eq!(resolve_input_with("hi", "not a url").host_str(), Some("www.google.com"));
    }

    #[test]
    fn empty_input_is_start_page() {
        assert_eq!(resolve_input("  ").as_str(), "https://servo.org/");
    }
}
