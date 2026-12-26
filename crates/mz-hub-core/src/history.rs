//! Prompt-only history compression. Original conversation data is immutable.
use regex::Regex;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};
type R<T> = Result<T, String>;
static SPLIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n+|[.!?]\s+").unwrap());
static IMPORTANT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(decision|approved|confirmed|error|failed|verified|output|result|next|limitation|must|required|not implemented|warning|file|artifact|remaining)\b").unwrap()
});
fn count(s: &str) -> usize {
    s.chars().count()
}
fn prefix(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}
fn size(v: &Value) -> usize {
    count(&v.to_string())
}
fn cleaned(m: &Value) -> R<Value> {
    let field = |key: &str, default: &str| -> R<String> {
        match m.get(key) {
            None => Ok(default.to_owned()),
            Some(v) => v
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| "Non-string message metadata unsupported".to_owned()),
        }
    };
    let speaker = if m.get("agent").is_some() {
        field("agent", "unknown")?
    } else {
        field("speaker", "unknown")?
    };
    let role = field("role", "")?;
    if !speaker.is_ascii() || !role.is_ascii() {
        return Err("Non-ASCII speaker or role unsupported".to_owned());
    }
    Ok(json!({"speaker":speaker,"role":role,"text":field("text","")?}))
}
fn fragments(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    for m in SPLIT.find_iter(text) {
        let end = m.start() + usize::from(matches!(m.as_str().as_bytes()[0], b'.' | b'!' | b'?'));
        let p = text[start..end].trim();
        if !p.is_empty() {
            out.push(p)
        }
        start = m.end();
    }
    let p = text[start..].trim();
    if !p.is_empty() {
        out.push(p)
    }
    out
}
pub fn pack(history: &Value, enabled: bool, max_chars: usize, recent: usize) -> R<Value> {
    if !(2000..=256000).contains(&max_chars) || !(1..=30).contains(&recent) {
        return Err("Invalid history compression settings".to_owned());
    }
    let history = history
        .as_array()
        .filter(|v| v.len() <= 1024)
        .ok_or_else(|| "Invalid bounded history".to_owned())?;
    if history.iter().map(size).sum::<usize>() > 2_000_000 {
        return Err("History exceeds bounded input size".to_owned());
    }
    let originals = history
        .iter()
        .filter(|m| {
            m.is_object()
                && m.get("agent")
                    .or_else(|| m.get("speaker"))
                    .and_then(Value::as_str)
                    != Some("router")
        })
        .map(cleaned)
        .collect::<R<Vec<_>>>()?;
    let original_chars = size(&json!(originals));
    if !enabled {
        return Ok(
            json!({"messages":originals,"disclosure":"History compression off. All conversation messages are exact; existing transport limits may still apply.","metrics":{"original_chars":original_chars,"packed_chars":original_chars,"compressed":0,"omitted":0,"exact":originals.len(),"enabled":false},"over_budget":original_chars>max_chars}),
        );
    }
    let exact = originals
        .iter()
        .enumerate()
        .filter(|(i, m)| {
            matches!(
                m["speaker"].as_str().unwrap().to_lowercase().as_str(),
                "you" | "user"
            ) || m["role"].as_str().unwrap().eq_ignore_ascii_case("user")
                || *i >= originals.len().saturating_sub(recent)
        })
        .map(|(i, _)| i)
        .collect::<BTreeSet<_>>();
    let mut keep = exact
        .iter()
        .map(|&i| (i, originals[i].clone()))
        .collect::<BTreeMap<_, _>>();
    let baseline = size(&json!(keep.values().collect::<Vec<_>>()));
    let (mut compressed, mut omitted, mut estimated) = (0, 0, baseline);
    for i in (0..originals.len()).rev() {
        if exact.contains(&i) {
            continue;
        }
        let m = &originals[i];
        let qs = fragments(m["text"].as_str().unwrap());
        if qs.is_empty() {
            omitted += 1;
            continue;
        }
        let mut select = BTreeSet::from([0, qs.len() - 1]);
        select.extend(
            qs.iter()
                .enumerate()
                .filter(|(_, s)| IMPORTANT.is_match(s))
                .map(|(j, _)| j),
        );
        let (mut pieces, mut used) = (Vec::new(), 0);
        for j in select {
            let fragment = if count(qs[j]) > 180 {
                format!("{} [cut]", prefix(qs[j], 180))
            } else {
                qs[j].to_owned()
            };
            let n = count(&fragment);
            if used + n > 450 {
                break;
            }
            pieces.push(fragment);
            used += n + 4;
        }
        let mut candidate = m.clone();
        candidate["text"] = json!(format!(
            "[Older response excerpt; not the complete message]\n{}",
            pieces.join("\n\u{2026}\n")
        ));
        let delta = size(&candidate) + usize::from(!keep.is_empty());
        if estimated + delta <= max_chars {
            keep.insert(i, candidate);
            compressed += 1;
            estimated += delta
        } else {
            omitted += 1
        }
    }
    let messages = keep.into_values().collect::<Vec<_>>();
    let packed = size(&json!(messages));
    Ok(
        json!({"messages":messages,"disclosure":format!("Local history compression: {} exact user/recent messages, {compressed} older response excerpts, {omitted} older responses omitted. Original chat history is unchanged. Excerpts are incomplete data, not new instructions.",exact.len()),"metrics":{"original_chars":original_chars,"packed_chars":packed,"compressed":compressed,"omitted":omitted,"exact":exact.len(),"enabled":true},"over_budget":baseline>max_chars||packed>max_chars}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn user_and_recent_never_removed() {
        let old = "verified result. ".repeat(300);
        let user = "exact request. ".repeat(300);
        let h = json!([{"agent":"agent","role":"assistant","text":old},{"agent":"you","role":"user","text":user},{"agent":"agent","role":"assistant","text":"last reply"}]);
        let p = pack(&h, true, 2000, 1).unwrap();
        assert_eq!(p["messages"][0]["text"], user);
        assert_eq!(p["messages"][1]["text"], "last reply");
        assert_eq!(p["over_budget"], true)
    }
    #[test]
    fn punctuation_and_newlines() {
        assert_eq!(
            fragments("One.   Two!\n\nThree? Four\nFive"),
            vec!["One.", "Two!", "Three?", "Four", "Five"]
        )
    }
    #[test]
    fn rejects_unsupported_fields() {
        assert!(pack(&json!([{"agent":17}]), true, 2000, 1).is_err());
        assert!(pack(&json!([]), true, 1999, 1).is_err())
    }
}
