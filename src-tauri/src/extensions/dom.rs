use scraper::{ElementRef, Html, Selector};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DomNodeSnapshot {
    pub outer_html: String,
    pub inner_html: String,
    pub text: String,
    pub attrs: HashMap<String, String>,
}

fn snapshot_element(el: ElementRef<'_>) -> DomNodeSnapshot {
    let attrs: HashMap<String, String> = el
        .value()
        .attrs()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let text = el.text().collect::<Vec<_>>().join("").trim().to_string();
    DomNodeSnapshot {
        outer_html: el.html(),
        inner_html: el.inner_html(),
        text,
        attrs,
    }
}

pub fn select_all_json(html: &str, css: &str) -> String {
    let Ok(selector) = Selector::parse(css) else {
        return "[]".to_string();
    };
    let doc = Html::parse_fragment(html);
    let nodes: Vec<DomNodeSnapshot> = doc.select(&selector).map(snapshot_element).collect();
    serde_json::to_string(&nodes).unwrap_or_else(|_| "[]".to_string())
}

pub fn select_first_json(html: &str, css: &str) -> String {
    let Ok(selector) = Selector::parse(css) else {
        return "null".to_string();
    };
    let doc = Html::parse_fragment(html);
    let node = doc.select(&selector).next().map(snapshot_element);
    serde_json::to_string(&node).unwrap_or_else(|_| "null".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_elements_and_attributes_via_scraper() {
        let html = r#"<div class="card"><a href="/ep/1" title="Ep 1"><span>Episode 1</span></a></div>"#;
        let first: serde_json::Value =
            serde_json::from_str(&select_first_json(html, "div.card a")).expect("json");
        assert_eq!(first["attrs"]["href"], "/ep/1");
        assert_eq!(first["text"], "Episode 1");

        let all: serde_json::Value =
            serde_json::from_str(&select_all_json(html, "nonexistent")).expect("json");
        assert_eq!(all.as_array().expect("array").len(), 0);
        // Invalid selector returns empty JSON instead of panicking
        assert_eq!(select_all_json(html, "div[[[invalid"), "[]");
    }
}
