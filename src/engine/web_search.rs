use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use std::time::Duration;
use url::Url;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebCitation {
    pub title: String,
    pub uri: String,
    pub snippet: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebSearchResponse {
    pub query: String,
    pub source: String,
    pub summary: String,
    pub citations: Vec<WebCitation>,
}

/// Validates any optional URL supplied for inspection, blocking private, link-local,
/// and loopback addresses as well as non-http(s) schemes.
pub fn validate_public_url(raw_url: &str) -> Result<String> {
    let parsed = Url::parse(raw_url.trim())?;
    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        bail!("Only http:// and https:// URLs are permitted.");
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| anyhow::anyhow!("URL is missing a host."))?
        .to_lowercase();

    if host == "localhost"
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || host == "169.254.169.254"
    {
        bail!("Private or loopback host '{}' is blocked by network policy.", host);
    }

    let ip_candidate = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = ip_candidate.parse::<IpAddr>() {
        let is_private = match ip {
            IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_broadcast()
                    || v4.is_multicast()
            }
            IpAddr::V6(v6) => {
                let segs = v6.segments();
                let is_ula = (segs[0] & 0xfe00) == 0xfc00;
                let is_link_local = (segs[0] & 0xffc0) == 0xfe80;
                let mapped_private = v6.to_ipv4_mapped().map(|v4| {
                    v4.is_loopback()
                        || v4.is_private()
                        || v4.is_link_local()
                        || v4.is_unspecified()
                        || v4.is_broadcast()
                }).unwrap_or(false);
                v6.is_loopback()
                    || v6.is_unspecified()
                    || v6.is_multicast()
                    || is_ula
                    || is_link_local
                    || mapped_private
            }
        };
        if is_private {
            bail!("Private or loopback IP '{}' is blocked by network policy.", ip);
        }
    }

    Ok(parsed.to_string())
}

async fn fetch_json_with_retry(
    client: &reqwest::Client,
    url: &str,
    query: &[(&str, &str)],
) -> Option<serde_json::Value> {
    for attempt in 0..2 {
        match client.get(url).query(query).send().await {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(json) = resp.json::<serde_json::Value>().await {
                    return Some(json);
                }
            }
            Ok(resp) if matches!(resp.status().as_u16(), 429 | 500 | 502 | 503 | 504) && attempt == 0 => {
                tokio::time::sleep(Duration::from_millis(350)).await;
                continue;
            }
            _ => {
                if attempt == 0 {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    continue;
                }
            }
        }
        break;
    }
    None
}

/// Fetches a public URL safely (SSRF-validated), retries once on transient errors,
/// and strips `<script>`/`<style>`/HTML tags into readable plain text.
pub async fn fetch_public_webpage_clean(raw_url: &str, max_chars: usize) -> Result<(u16, String)> {
    let safe_url = validate_public_url(raw_url)?;
    let client = reqwest::Client::builder()
        .user_agent("Castforge-Native-Rust/3.5")
        .timeout(Duration::from_secs(10))
        .build()?;

    let mut last_err = String::new();
    for attempt in 0..2 {
        match client.get(&safe_url).send().await {
            Ok(resp) => {
                let status = resp.status();
                if matches!(status.as_u16(), 429 | 502 | 503 | 504) && attempt == 0 {
                    tokio::time::sleep(Duration::from_millis(450)).await;
                    continue;
                }
                let body = resp.text().await.unwrap_or_default();
                let clean = if body.contains("<html") || body.contains("<HTML") || body.contains("<body") {
                    strip_html_to_readable_text(&body)
                } else {
                    body
                };
                let truncated: String = clean.chars().take(max_chars).collect();
                return Ok((status.as_u16(), truncated));
            }
            Err(e) => {
                last_err = e.to_string();
                if attempt == 0 {
                    tokio::time::sleep(Duration::from_millis(400)).await;
                }
            }
        }
    }
    bail!("Failed fetching {}: {}", safe_url, last_err)
}

/// Performs live technical web search across DuckDuckGo Instant Answers, StackOverflow,
/// Wikipedia, Crates.io, and npm registry over Rust native rustls HTTPS with retries & dedup.
pub async fn search_live_web(
    query: &str,
    optional_url: Option<&str>,
) -> Result<WebSearchResponse> {
    let clean_query = query.trim();
    if clean_query.len() < 2 {
        bail!("Search query must be at least 2 characters.");
    }

    if let Some(u) = optional_url {
        if !u.trim().is_empty() {
            validate_public_url(u)?;
        }
    }

    let client = reqwest::Client::builder()
        .user_agent("Castforge-Native-Rust/3.5")
        .timeout(Duration::from_secs(9))
        .build()?;

    let mut citations = Vec::new();
    let mut summary_parts = Vec::new();

    // 1. DuckDuckGo Instant Answer JSON API
    if let Some(json) = fetch_json_with_retry(
        &client,
        "https://api.duckduckgo.com/",
        &[
            ("q", clean_query),
            ("format", "json"),
            ("no_html", "1"),
            ("skip_disambig", "1"),
        ],
    )
    .await
    {
        let abs = json["AbstractText"].as_str().unwrap_or("").trim();
        let abs_url = json["AbstractURL"].as_str().unwrap_or("").trim();
        let heading = json["Heading"].as_str().unwrap_or(clean_query);
        if !abs.is_empty() && !abs_url.is_empty() {
            summary_parts.push(format!("Reference ({}): {}", heading, abs));
            citations.push(WebCitation {
                title: format!("{} — Instant Reference", heading),
                uri: abs_url.to_string(),
                snippet: abs.chars().take(240).collect(),
            });
        }
        if let Some(topics) = json["RelatedTopics"].as_array() {
            for t in topics.iter().take(3) {
                if let (Some(txt), Some(url)) = (t["Text"].as_str(), t["FirstURL"].as_str()) {
                    if !txt.trim().is_empty() && !url.trim().is_empty() {
                        citations.push(WebCitation {
                            title: txt.chars().take(70).collect(),
                            uri: url.to_string(),
                            snippet: txt.chars().take(220).collect(),
                        });
                    }
                }
            }
        }
    }

    // 2. StackOverflow / StackExchange Engineering Q&A
    if let Some(json) = fetch_json_with_retry(
        &client,
        "https://api.stackexchange.com/2.3/search/advanced",
        &[
            ("order", "desc"),
            ("sort", "relevance"),
            ("site", "stackoverflow"),
            ("pagesize", "3"),
            ("q", clean_query),
        ],
    )
    .await
    {
        if let Some(items) = json["items"].as_array() {
            for item in items {
                let title = item["title"].as_str().unwrap_or("");
                let link = item["link"].as_str().unwrap_or("");
                let score = item["score"].as_i64().unwrap_or(0);
                let answered = item["is_answered"].as_bool().unwrap_or(false);
                if !title.is_empty() && !link.is_empty() {
                    citations.push(WebCitation {
                        title: format!("{} (StackOverflow)", strip_basic_html(title)),
                        uri: link.to_string(),
                        snippet: format!("Score {} · Answered: {}", score, answered),
                    });
                }
            }
        }
    }

    // 3. Wikipedia OpenSearch API
    if let Some(json) = fetch_json_with_retry(
        &client,
        "https://en.wikipedia.org/w/api.php",
        &[
            ("action", "query"),
            ("list", "search"),
            ("srsearch", clean_query),
            ("utf8", ""),
            ("format", "json"),
            ("srlimit", "3"),
        ],
    )
    .await
    {
        if let Some(items) = json["query"]["search"].as_array() {
            for item in items {
                let title = item["title"].as_str().unwrap_or("Wikipedia").to_string();
                let pageid = item["pageid"].as_u64().unwrap_or(0);
                let snippet = strip_basic_html(item["snippet"].as_str().unwrap_or(""));
                if summary_parts.is_empty() && !snippet.is_empty() {
                    summary_parts.push(format!("Technical Overview: {}", snippet));
                }
                citations.push(WebCitation {
                    title: format!("{} — Wikipedia", title),
                    uri: format!("https://en.wikipedia.org/?curid={}", pageid),
                    snippet,
                });
            }
        }
    }

    // 4. Crates.io Rust Ecosystem Search
    if let Some(json) = fetch_json_with_retry(
        &client,
        "https://crates.io/api/v1/crates",
        &[("q", clean_query), ("per_page", "3")],
    )
    .await
    {
        if let Some(crates) = json["crates"].as_array() {
            let mut crate_names = Vec::new();
            for c in crates {
                let name = c["name"].as_str().unwrap_or("").to_string();
                let version = c["newest_version"].as_str().unwrap_or("0.0.0");
                let desc = c["description"]
                    .as_str()
                    .unwrap_or("Rust crate on crates.io")
                    .to_string();
                if !name.is_empty() {
                    crate_names.push(format!("{}@{}", name, version));
                    citations.push(WebCitation {
                        title: format!("{}@{} (crates.io)", name, version),
                        uri: format!("https://crates.io/crates/{}", name),
                        snippet: desc,
                    });
                }
            }
            if !crate_names.is_empty() {
                summary_parts.push(format!("Rust Crates: {}", crate_names.join(", ")));
            }
        }
    }

    // 5. npm Registry Search
    if let Some(json) = fetch_json_with_retry(
        &client,
        "https://registry.npmjs.org/-/v1/search",
        &[("text", clean_query), ("size", "3")],
    )
    .await
    {
        if let Some(objs) = json["objects"].as_array() {
            for obj in objs {
                let name = obj["package"]["name"].as_str().unwrap_or("");
                let ver = obj["package"]["version"].as_str().unwrap_or("latest");
                let desc = obj["package"]["description"]
                    .as_str()
                    .unwrap_or("npm package")
                    .to_string();
                if !name.is_empty() {
                    citations.push(WebCitation {
                        title: format!("{}@{} (npm)", name, ver),
                        uri: format!("https://www.npmjs.com/package/{}", name),
                        snippet: desc,
                    });
                }
            }
        }
    }

    // Deduplicate URIs cleanly
    let mut seen_uris = std::collections::HashSet::new();
    citations.retain(|c| seen_uris.insert(c.uri.clone()));

    let summary = if summary_parts.is_empty() {
        format!(
            "Retrieved {} live technical references for '{}'.",
            citations.len(),
            clean_query
        )
    } else {
        summary_parts.join("\n\n")
    };

    Ok(WebSearchResponse {
        query: clean_query.to_string(),
        source: "native_rust_web_index".to_string(),
        summary,
        citations,
    })
}

pub fn strip_html_to_readable_text(html: &str) -> String {
    let mut cleaned = html.to_string();
    for (open, close) in [("<script", "</script>"), ("<style", "</style>")] {
        loop {
            let low = cleaned.to_lowercase();
            let Some(s) = low.find(open) else { break };
            if let Some(e_rel) = low[s..].find(close) {
                cleaned.replace_range(s..(s + e_rel + close.len()), " ");
            } else {
                cleaned.truncate(s);
                break;
            }
        }
    }
    let stripped = strip_basic_html(&cleaned);
    let mut out = String::with_capacity(stripped.len().min(16_384));
    let mut last_ws = false;
    for ch in stripped.chars() {
        if ch.is_whitespace() {
            if !last_ws {
                out.push(if ch == '\n' { '\n' } else { ' ' });
            }
            last_ws = true;
        } else {
            out.push(ch);
            last_ws = false;
        }
    }
    out.trim().to_string()
}

fn strip_basic_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut inside_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => inside_tag = true,
            '>' => inside_tag = false,
            _ if !inside_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_ssrf_private_and_loopback_urls() {
        assert!(validate_public_url("http://127.0.0.1:8080/admin").is_err());
        assert!(validate_public_url("http://localhost:3000").is_err());
        assert!(validate_public_url("http://169.254.169.254/latest/meta-data").is_err());
        assert!(validate_public_url("file:///C:/Windows/win.ini").is_err());
        assert!(validate_public_url("https://docs.rs/egui").is_ok());
    }

    #[test]
    fn strips_scripts_styles_and_html_tags_cleanly() {
        let html = "<html><head><style>body{color:red}</style><script>alert(1)</script></head><body><h1>Hello</h1><p>Rust   IDE</p></body></html>";
        let text = strip_html_to_readable_text(html);
        assert!(text.contains("Hello"));
        assert!(text.contains("Rust IDE"));
        assert!(!text.contains("alert(1)"));
        assert!(!text.contains("color:red"));
    }
}
