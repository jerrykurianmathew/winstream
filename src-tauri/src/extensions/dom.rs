use scraper::{ElementRef, Html, Node, Selector};
use serde::Serialize;
use std::collections::HashMap;

const MAX_DOM_NODES: usize = 100_000;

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

#[derive(Debug, Serialize)]
struct TreeNode {
    t: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    n: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    a: Option<HashMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    d: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    p: Option<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    c: Vec<usize>,
}

pub fn parse_dom_tree_json(html: &str) -> String {
    let doc = Html::parse_document(html);
    let mut nodes: Vec<TreeNode> = Vec::new();
    let mut stack = vec![(doc.tree.root(), None::<usize>)];

    while let Some((node_ref, parent_idx)) = stack.pop() {
        if nodes.len() >= MAX_DOM_NODES {
            break;
        }
        let idx = match node_ref.value() {
            Node::Document => {
                let i = nodes.len();
                nodes.push(TreeNode {
                    t: 0,
                    n: None,
                    a: None,
                    d: None,
                    p: None,
                    c: Vec::new(),
                });
                i
            }
            Node::Element(el) => {
                let mut attrs = HashMap::new();
                for (k, v) in el.attrs() {
                    attrs.insert(k.to_string(), v.to_string());
                }
                let i = nodes.len();
                nodes.push(TreeNode {
                    t: 1,
                    n: Some(el.name().to_ascii_lowercase()),
                    a: (!attrs.is_empty()).then_some(attrs),
                    d: None,
                    p: parent_idx,
                    c: Vec::new(),
                });
                i
            }
            Node::Text(text) => {
                let i = nodes.len();
                nodes.push(TreeNode {
                    t: 3,
                    n: None,
                    a: None,
                    d: Some(text.text.as_ref().to_string()),
                    p: parent_idx,
                    c: Vec::new(),
                });
                if let Some(p) = parent_idx {
                    nodes[p].c.push(i);
                }
                continue;
            }
            _ => continue,
        };

        if let Some(p) = parent_idx {
            nodes[p].c.push(idx);
        }

        let children: Vec<_> = node_ref.children().collect();
        for child in children.into_iter().rev() {
            stack.push((child, Some(idx)));
        }
    }

    serde_json::to_string(&nodes).unwrap_or_else(|_| "[]".to_string())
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

    #[test]
    fn serializes_html_dom_tree_with_entities_and_hierarchy() {
        let html = r#"<div class="box"><a href="/x?a=1&amp;b=2" data-id="7">One &amp; Two</a></div>"#;
        let nodes: Vec<serde_json::Value> =
            serde_json::from_str(&parse_dom_tree_json(html)).expect("tree json");
        assert!(!nodes.is_empty());
        assert_eq!(nodes[0]["t"], 0);

        let anchor = nodes
            .iter()
            .find(|n| n["t"] == 1 && n["n"] == "a")
            .expect("anchor node");
        assert_eq!(anchor["a"]["href"], "/x?a=1&b=2");
        assert_eq!(anchor["a"]["data-id"], "7");
        let text_idx = anchor["c"][0].as_u64().expect("text child idx") as usize;
        assert_eq!(nodes[text_idx]["t"], 3);
        assert_eq!(nodes[text_idx]["d"], "One & Two");
    }
}
