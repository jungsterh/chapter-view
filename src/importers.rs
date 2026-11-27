//! Convert plan text in different formats into chapters.
//!
//! - `markdown`: headings become chapters; sub-headings, list items and
//!   checkboxes become sections; paragraphs become the summary.
//! - `outline`: plain text; lines with no indent are chapters, indented lines
//!   (or "-", "*", "1." items) are sections.
//! - `json`: `{ title?, description?, chapters: [...] }` or an array of chapters.
//!   `modules`, `weeks`, `units`, `phases` and `milestones` also work.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize;
use serde_json::Value;

use crate::model::{Resource, SourceFormat};

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum DraftSection {
    Title(String),
    Full {
        title: String,
        #[serde(default)]
        done: bool,
    },
}

impl DraftSection {
    pub fn title(&self) -> &str {
        match self {
            Self::Title(t) | Self::Full { title: t, .. } => t,
        }
    }
    pub fn done(&self) -> bool {
        matches!(self, Self::Full { done: true, .. })
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct DraftChapter {
    pub title: String,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub sections: Vec<DraftSection>,
    #[serde(default)]
    pub resources: Vec<Resource>,
}

#[derive(Debug, Clone, Default)]
pub struct DraftPlan {
    pub title: Option<String>,
    pub description: Option<String>,
    pub chapters: Vec<DraftChapter>,
}

static LIST_ITEM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(?:[-*+]|\d+[.)])\s+(?:\[( |x|X)\]\s+)?(.*)$").unwrap());
static HEADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(#{1,6})\s+(.*?)\s*#*\s*$").unwrap());
static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[([^\]]+)\]\((https?://[^)\s]+)\)").unwrap());
static FENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*```").unwrap());
static CHAPTER_WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\s*(chapter|module|week|unit|part|day)\b").unwrap());
static WS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

fn clean_title(s: &str) -> String {
    let s = s.replace("**", "").replace("__", "").replace('`', "");
    WS.replace_all(&s, " ").trim().to_string()
}

fn extract_links(text: &str) -> Vec<Resource> {
    LINK.captures_iter(text).map(|c| Resource { title: c[1].to_string(), url: Some(c[2].to_string()) }).collect()
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

pub fn parse_markdown(text: &str) -> DraftPlan {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = text.split('\n').collect();

    // Find the heading levels in use.
    let mut levels: BTreeMap<usize, usize> = BTreeMap::new();
    let mut in_code = false;
    for line in &lines {
        if FENCE.is_match(line) {
            in_code = !in_code;
            continue;
        }
        if in_code {
            continue;
        }
        if let Some(m) = HEADING.captures(line) {
            *levels.entry(m[1].len()).or_default() += 1;
        }
    }
    let sorted: Vec<usize> = levels.keys().copied().collect();
    let Some(&top) = sorted.first() else {
        // No headings: treat it as an outline.
        return parse_outline(&text);
    };
    let (title_level, chapter_level) = if levels[&top] == 1 && sorted.len() > 1 {
        // A single top heading is the plan title; the next level holds chapters.
        (Some(top), sorted[1])
    } else {
        (None, top)
    };

    let mut plan = DraftPlan::default();
    let mut summary: Vec<String> = vec![];
    let mut desc: Vec<String> = vec![];
    let mut in_code = false;

    fn flush(plan: &mut DraftPlan, summary: &mut Vec<String>) {
        if let Some(cur) = plan.chapters.last_mut() {
            if !summary.is_empty() {
                let s = WS.replace_all(&summary.join(" "), " ").trim().to_string();
                cur.summary = Some(match cur.summary.take() {
                    Some(prev) if !prev.is_empty() => format!("{prev} {s}"),
                    _ => s,
                });
            }
        }
        summary.clear();
    }

    for raw in lines {
        if FENCE.is_match(raw) {
            in_code = !in_code;
            continue;
        }
        if in_code {
            continue;
        }
        if let Some(h) = HEADING.captures(raw) {
            let level = h[1].len();
            let title = clean_title(&h[2]);
            if Some(level) == title_level {
                plan.title = Some(title);
            } else if level == chapter_level {
                flush(&mut plan, &mut summary);
                plan.chapters.push(DraftChapter { title, ..Default::default() });
            } else if level > chapter_level && !plan.chapters.is_empty() {
                flush(&mut plan, &mut summary);
                plan.chapters.last_mut().unwrap().sections.push(DraftSection::Title(title));
            }
            continue;
        }
        if let (Some(li), Some(cur)) = (LIST_ITEM.captures(raw), plan.chapters.last_mut()) {
            // Only top-level list items become sections; nested items are
            // usually detail of the parent item.
            let body = &li[2];
            cur.resources.extend(extract_links(body));
            if indent_of(raw) <= 1 {
                let done = li.get(1).is_some_and(|m| m.as_str().eq_ignore_ascii_case("x"));
                cur.sections.push(DraftSection::Full { title: clean_title(&LINK.replace_all(body, "$1")), done });
            }
            continue;
        }
        let t = raw.trim();
        if t.is_empty() {
            continue;
        }
        if let Some(cur) = plan.chapters.last_mut() {
            cur.resources.extend(extract_links(t));
            summary.push(LINK.replace_all(t, "$1").to_string());
        } else {
            desc.push(t.to_string());
        }
    }
    flush(&mut plan, &mut summary);
    if !desc.is_empty() {
        plan.description = Some(desc.join(" ").trim().to_string());
    }
    plan
}

pub fn parse_outline(text: &str) -> DraftPlan {
    let mut plan = DraftPlan::default();
    for raw in text.replace("\r\n", "\n").split('\n') {
        if raw.trim().is_empty() {
            continue;
        }
        let li = LIST_ITEM.captures(raw);
        let has_current = !plan.chapters.is_empty();
        let is_child = indent_of(raw) > 0 || li.as_ref().is_some_and(|m| has_current && !CHAPTER_WORD.is_match(&m[2]));
        if !is_child || !has_current {
            let base = li.as_ref().map(|m| m[2].to_string()).unwrap_or_else(|| raw.to_string());
            let title = clean_title(base.trim_start_matches('#'));
            plan.chapters.push(DraftChapter { title, ..Default::default() });
        } else {
            let (title, done) = match &li {
                Some(m) => (clean_title(&m[2]), m.get(1).is_some_and(|x| x.as_str().eq_ignore_ascii_case("x"))),
                None => (clean_title(raw.trim()), false),
            };
            plan.chapters.last_mut().unwrap().sections.push(DraftSection::Full { title, done });
        }
    }
    plan
}

fn str_of(o: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| o.get(*k).and_then(|v| v.as_str()).map(str::to_string))
}

fn chapter_from_json(c: &Value, i: usize) -> Result<DraftChapter, String> {
    if let Some(s) = c.as_str() {
        return Ok(DraftChapter { title: s.to_string(), ..Default::default() });
    }
    let Some(o) = c.as_object() else {
        return Err(format!("Chapter {} must be a string or an object.", i + 1));
    };
    let title = str_of(o, &["title", "name", "heading"]).unwrap_or_else(|| format!("Chapter {}", i + 1));
    let raw_sections = ["sections", "topics", "lessons", "items", "tasks"].iter().find_map(|k| o.get(*k).and_then(|v| v.as_array()));
    let sections = raw_sections
        .map(|arr| {
            arr.iter()
                .filter_map(|s| match s {
                    Value::String(t) => Some(DraftSection::Title(t.clone())),
                    Value::Object(so) => Some(DraftSection::Full {
                        title: str_of(so, &["title", "name"]).unwrap_or_default(),
                        done: so.get("done").and_then(|d| d.as_bool()).unwrap_or(false),
                    }),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    let resources = o
        .get("resources")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|r| match r {
                    Value::String(s) => Some(Resource { title: s.clone(), url: (s.starts_with("http://") || s.starts_with("https://")).then(|| s.clone()) }),
                    Value::Object(ro) => Some(Resource { title: str_of(ro, &["title", "name", "url"]).unwrap_or_default(), url: str_of(ro, &["url", "href"]) }),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(DraftChapter { title, summary: str_of(o, &["summary", "description", "goal"]), sections, resources })
}

pub fn parse_json(text: &str) -> Result<DraftPlan, String> {
    let data: Value = serde_json::from_str(text).map_err(|e| format!("Plan JSON is not valid: {e}"))?;
    match &data {
        Value::Array(arr) => {
            Ok(DraftPlan { chapters: arr.iter().enumerate().map(|(i, c)| chapter_from_json(c, i)).collect::<Result<_, _>>()?, ..Default::default() })
        }
        Value::Object(o) => {
            let chapters = ["chapters", "modules", "weeks", "units", "phases", "milestones"]
                .iter()
                .find_map(|k| o.get(*k).and_then(|v| v.as_array()))
                .ok_or_else(|| "Plan JSON needs a \"chapters\" array (or \"modules\", \"weeks\", \"units\", \"phases\", \"milestones\").".to_string())?;
            Ok(DraftPlan {
                title: str_of(o, &["title"]),
                description: str_of(o, &["description"]),
                chapters: chapters.iter().enumerate().map(|(i, c)| chapter_from_json(c, i)).collect::<Result<_, _>>()?,
            })
        }
        _ => Err("Plan JSON must be an object or an array.".into()),
    }
}

pub fn parse_plan_source(format: SourceFormat, text: &str) -> Result<DraftPlan, String> {
    match format {
        SourceFormat::Markdown => Ok(parse_markdown(text)),
        SourceFormat::Outline => Ok(parse_outline(text)),
        SourceFormat::Json | SourceFormat::Chapters => parse_json(text),
    }
}

/// Guess the format of plan text when the caller does not give one.
pub fn detect_format(text: &str) -> SourceFormat {
    static MD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^#{1,6}\s").unwrap());
    let t = text.trim();
    if t.starts_with('{') || t.starts_with('[') {
        SourceFormat::Json
    } else if MD.is_match(t) {
        SourceFormat::Markdown
    } else {
        SourceFormat::Outline
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_title_chapters_sections() {
        let p = parse_markdown(
            "# Learn Rust\nA plan.\n\n## Basics\nOwnership first. See [book](https://doc.rust-lang.org/book/).\n- [x] Install\n- [ ] Variables\n  - nested detail\n### Borrowing\n\n## Traits\n- Generics\n```\n## not a chapter\n```\n",
        );
        assert_eq!(p.title.as_deref(), Some("Learn Rust"));
        assert_eq!(p.description.as_deref(), Some("A plan."));
        assert_eq!(p.chapters.len(), 2);
        let b = &p.chapters[0];
        assert_eq!(b.title, "Basics");
        assert_eq!(b.sections.iter().map(|s| s.title()).collect::<Vec<_>>(), ["Install", "Variables", "Borrowing"]);
        assert!(b.sections[0].done() && !b.sections[1].done());
        assert_eq!(b.summary.as_deref(), Some("Ownership first. See book."));
        assert_eq!(b.resources[0].url.as_deref(), Some("https://doc.rust-lang.org/book/"));
        assert_eq!(p.chapters[1].sections.len(), 1);
    }

    #[test]
    fn outline_and_json() {
        let o = parse_outline("Week 1: Setup\n  install tools\n  - [x] hello world\nWeek 2: Data\n- Week 3: More\n");
        assert_eq!(o.chapters.len(), 3);
        assert_eq!(o.chapters[0].sections.len(), 2);
        assert!(o.chapters[0].sections[1].done());

        let j = parse_json(r#"{"title":"T","modules":[{"name":"A","topics":["x",{"title":"y","done":true}]},"B"]}"#).unwrap();
        assert_eq!(j.title.as_deref(), Some("T"));
        assert_eq!(j.chapters[0].title, "A");
        assert!(j.chapters[0].sections[1].done());
        assert_eq!(j.chapters[1].title, "B");
        assert!(parse_json("{}").is_err());
        assert_eq!(detect_format("## a"), SourceFormat::Markdown);
        assert_eq!(detect_format("[1]"), SourceFormat::Json);
        assert_eq!(detect_format("a\n  b"), SourceFormat::Outline);
    }
}
