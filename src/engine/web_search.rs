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

    if let Ok(ip) = host.parse::<IpAddr>() {
        let is_private = match ip {
            IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_broadcast()
            }
            IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified(),
        };
        if is_private {
            bail!("Private or loopback IP '{}' is blocked by network policy.", ip);
        }
    }

    Ok(parsed.to_string())
}

/// Performs live technical web search using Wikipedia, npm registry, and HackerNews Algolia APIs
/// over Rust native rustls HTTPS.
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
        .user_agent("Castforge-Native-Rust/1.0")
        .timeout(Duration::from_secs(8))
        .build()?;

    let mut citations = Vec::new();
    let mut summary_parts = Vec::new();

    // 1. Wikipedia OpenSearch API
    if let Ok(resp) = client
        .get("https://en.wikipedia.org/w/api.php")
        .query(&[
            ("action", "query"),
            ("list", "search"),
            ("srsearch", clean_query),
            ("utf8", ""),
            ("format", "json"),
            ("srlimit", "3"),
        ])
        .send()
        .await
    {
        if let Ok(json) = resp.json::<serde_json::Value>().await {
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
    }

    // 2. Crates.io Rust Ecosystem Search (ideal for Rust + Systems engineering)
    if let Ok(resp) = client
        .get("https://crates.io/api/v1/crates")
        .query(&[("q", clean_query), ("per_page", "3")])
        .send()
        .await
    {
        if let Ok(json) = resp.json::<serde_json::Value>().await {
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
    }

    // 3. npm Registry Search
    if let Ok(resp) = client
        .get("https://registry.npmjs.org/-/v1/search")
        .query(&[("text", clean_query), ("size", "3")])
        .send()
        .await
    {
        if let Ok(json) = resp.json::<serde_json::Value>().await {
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
    }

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
}
