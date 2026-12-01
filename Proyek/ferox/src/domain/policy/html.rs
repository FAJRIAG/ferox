//! Domain Policy — parser HTML murni untuk ekstraksi teks web & hasil DuckDuckGo HTML.

use regex::Regex;
use std::sync::OnceLock;
use url::Url;

#[derive(Debug, Clone, PartialEq)]
pub struct SearchResultItem {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

pub fn decode_html_entities(s: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?i)&(#x[0-9a-f]+|#\d+|[a-z]+);").unwrap());
    re.replace_all(s, |caps: &regex::Captures| {
        let code = &caps[1];
        let lc = code.to_lowercase();
        match lc.as_str() {
            "amp" => "&".to_string(),
            "lt" => "<".to_string(),
            "gt" => ">".to_string(),
            "quot" => "\"".to_string(),
            "apos" => "'".to_string(),
            "nbsp" => " ".to_string(),
            s if s.starts_with("#x") => u32::from_str_radix(&s[2..], 16)
                .ok()
                .and_then(char::from_u32)
                .map(|c| c.to_string())
                .unwrap_or_else(|| caps[0].to_string()),
            s if s.starts_with('#') => s[1..]
                .parse::<u32>()
                .ok()
                .and_then(char::from_u32)
                .map(|c| c.to_string())
                .unwrap_or_else(|| caps[0].to_string()),
            _ => caps[0].to_string(),
        }
    })
    .into_owned()
}

pub fn html_to_text(html: &str) -> (String, String) {
    static TITLE_RE: OnceLock<Regex> = OnceLock::new();
    static COMMENT_RE: OnceLock<Regex> = OnceLock::new();
    static STRIP_BLOCK_RE: OnceLock<Regex> = OnceLock::new();
    static BR_RE: OnceLock<Regex> = OnceLock::new();
    static CLOSE_BLOCK_RE: OnceLock<Regex> = OnceLock::new();
    static LI_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_RE: OnceLock<Regex> = OnceLock::new();
    static SPACES_RE: OnceLock<Regex> = OnceLock::new();
    static NL_SPACE_RE: OnceLock<Regex> = OnceLock::new();
    static MULTI_NL_RE: OnceLock<Regex> = OnceLock::new();

    let comment_re = COMMENT_RE.get_or_init(|| Regex::new(r"(?s)<!--.*?-->").unwrap());
    let mut s = comment_re.replace_all(html, " ").into_owned();

    // Rust `regex` tidak mendukung backreference `\1`, jadi hapus tiap tag blok non-konten eksplisit.
    let strip_non_head = STRIP_BLOCK_RE.get_or_init(|| {
        Regex::new(r"(?is)<script\b[^>]*>.*?</script\s*>|<style\b[^>]*>.*?</style\s*>|<noscript\b[^>]*>.*?</noscript\s*>|<svg\b[^>]*>.*?</svg\s*>").unwrap()
    });
    s = strip_non_head.replace_all(&s, "\n").into_owned();

    let title_re = TITLE_RE.get_or_init(|| Regex::new(r"(?is)<title\b[^>]*>(.*?)</title\s*>").unwrap());
    let title = title_re
        .captures(&s)
        .map(|c| {
            let collapsed = c[1].split_whitespace().collect::<Vec<_>>().join(" ");
            decode_html_entities(&collapsed)
        })
        .unwrap_or_default();

    static HEAD_RE: OnceLock<Regex> = OnceLock::new();
    let head_re = HEAD_RE.get_or_init(|| Regex::new(r"(?is)<head\b[^>]*>.*?</head\s*>").unwrap());
    s = head_re.replace_all(&s, "\n").into_owned();

    let br_re = BR_RE.get_or_init(|| Regex::new(r"(?i)<(br|hr)\s*/?>").unwrap());
    s = br_re.replace_all(&s, "\n").into_owned();

    let close_re = CLOSE_BLOCK_RE.get_or_init(|| {
        Regex::new(r"(?i)</(p|div|section|article|header|footer|nav|main|h[1-6]|li|tr|blockquote|pre)>").unwrap()
    });
    s = close_re.replace_all(&s, "\n").into_owned();

    let li_re = LI_RE.get_or_init(|| Regex::new(r"(?i)<li\b[^>]*>").unwrap());
    s = li_re.replace_all(&s, "- ").into_owned();

    let tag_re = TAG_RE.get_or_init(|| Regex::new(r"<[^>]+>").unwrap());
    s = tag_re.replace_all(&s, " ").into_owned();

    let decoded = decode_html_entities(&s);
    let spaces_re = SPACES_RE.get_or_init(|| Regex::new(r"[ \t\x0c\x0b]+").unwrap());
    let decoded = spaces_re.replace_all(&decoded, " ");
    let nl_space_re = NL_SPACE_RE.get_or_init(|| Regex::new(r" *\n *").unwrap());
    let decoded = nl_space_re.replace_all(&decoded, "\n");
    let multi_nl_re = MULTI_NL_RE.get_or_init(|| Regex::new(r"\n{3,}").unwrap());
    let text = multi_nl_re.replace_all(&decoded, "\n\n").trim().to_string();

    (title, text)
}

pub fn parse_duckduckgo_html(html: &str, max_results: usize) -> Vec<SearchResultItem> {
    static A_TAG_RE: OnceLock<Regex> = OnceLock::new();
    static CLASS_RE: OnceLock<Regex> = OnceLock::new();
    static HREF_RE: OnceLock<Regex> = OnceLock::new();
    static SNIP_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_RE: OnceLock<Regex> = OnceLock::new();

    let a_tag_re = A_TAG_RE.get_or_init(|| Regex::new(r"(?is)<a\b([^>]*)>(.*?)</a>").unwrap());
    let class_re = CLASS_RE
        .get_or_init(|| Regex::new(r#"(?is)\bclass\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap());
    let href_re = HREF_RE
        .get_or_init(|| Regex::new(r#"(?is)\bhref\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap());
    let snip_re = SNIP_RE.get_or_init(|| {
        Regex::new(r#"(?is)<(?:a|div)\b[^>]*class\s*=\s*(?:"[^"]*result__snippet[^"]*"|'[^']*result__snippet[^']*')[^>]*>(.*?)</(?:a|div)>"#).unwrap()
    });
    let tag_re = TAG_RE.get_or_init(|| Regex::new(r"<[^>]+>").unwrap());

    let mut links: Vec<(String, String, usize)> = Vec::new();
    for cap in a_tag_re.captures_iter(html) {
        let m = cap.get(0).unwrap();
        let attrs = &cap[1];
        let Some(cls_cap) = class_re.captures(attrs) else {
            continue;
        };
        let cls = cls_cap
            .get(1)
            .or_else(|| cls_cap.get(2))
            .map(|c| c.as_str())
            .unwrap_or("");
        if !cls.split_whitespace().any(|tok| tok == "result__a") {
            continue;
        }
        let Some(href_cap) = href_re.captures(attrs) else {
            continue;
        };
        let raw_href = href_cap
            .get(1)
            .or_else(|| href_cap.get(2))
            .map(|c| c.as_str())
            .unwrap_or("");
        let mut href = decode_html_entities(raw_href);
        if let Ok(base) = Url::parse("https://html.duckduckgo.com") {
            if let Ok(parsed) = base.join(&href) {
                if let Some((_, uddg)) = parsed.query_pairs().find(|(k, _)| k == "uddg") {
                    href = uddg.into_owned();
                }
            }
        }
        let clean_title = tag_re.replace_all(&cap[2], "");
        let title = decode_html_entities(&clean_title.split_whitespace().collect::<Vec<_>>().join(" "));
        if !title.is_empty() && !href.is_empty() {
            links.push((title, href, m.start()));
        }
    }

    let mut snippets: Vec<(String, usize)> = Vec::new();
    for cap in snip_re.captures_iter(html) {
        let m = cap.get(0).unwrap();
        let clean = tag_re.replace_all(&cap[1], "");
        let snippet = decode_html_entities(&clean.split_whitespace().collect::<Vec<_>>().join(" "));
        snippets.push((snippet, m.start()));
    }

    let mut out = Vec::new();
    for (i, (title, url, pos)) in links.iter().enumerate() {
        if out.len() >= max_results {
            break;
        }
        let next_pos = links.get(i + 1).map(|l| l.2).unwrap_or(usize::MAX);
        let snippet = snippets
            .iter()
            .find(|(_, sp)| *sp > *pos && *sp < next_pos)
            .map(|(s, _)| s.clone())
            .unwrap_or_default();
        out.push(SearchResultItem {
            title: title.clone(),
            url: url.clone(),
            snippet,
        });
    }
    out
}
