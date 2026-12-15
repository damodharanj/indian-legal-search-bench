use regex::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

/// Canonical Indian legal text normalizer per Section 5.4 of SPEC.md.
///
/// Strips HTML tags, footnote superscripts, smart quotes, extra whitespace,
/// and normalizes section markers (`s.`, `Sec.`, `Section`) so formatting
/// differences (HTML vs. Markdown vs. XML) never cause false failures.
pub fn normalize_legal_text(input: &str) -> String {
    static RE_SUP: OnceLock<Regex> = OnceLock::new();
    static RE_HTML: OnceLock<Regex> = OnceLock::new();
    static RE_SECTION: OnceLock<Regex> = OnceLock::new();
    static RE_PUNCT: OnceLock<Regex> = OnceLock::new();
    static RE_WS: OnceLock<Regex> = OnceLock::new();

    let re_sup = RE_SUP.get_or_init(|| Regex::new(r"(?is)<sup[^>]*>.*?</sup>").unwrap());
    let re_html = RE_HTML.get_or_init(|| Regex::new(r"(?s)<[^>]+>").unwrap());
    let re_section = RE_SECTION.get_or_init(|| Regex::new(r"(?i)\b(?:sec(?:tion)?\.?|s\.)\s*").unwrap());
    let re_punct = RE_PUNCT.get_or_init(|| Regex::new(r"[^\w\s()\-/]").unwrap());
    let re_ws = RE_WS.get_or_init(|| Regex::new(r"\s+").unwrap());

    // 1. Replace smart quotes & dashes & Unicode superscripts
    let cleaned = input
        .replace(['\u{2018}', '\u{2019}', '\u{201A}', '\u{201B}'], "'")
        .replace(['\u{201C}', '\u{201D}', '\u{201E}', '\u{201F}'], "\"")
        .replace(['\u{2013}', '\u{2014}'], "-")
        .replace('\u{00A0}', " ")
        .replace(['\u{00B9}', '\u{00B2}', '\u{00B3}', '\u{2070}', '\u{2074}', '\u{2075}', '\u{2076}', '\u{2077}', '\u{2078}', '\u{2079}'], "");

    // 2. Strip HTML superscript blocks then all HTML tags
    let no_sup = re_sup.replace_all(&cleaned, " ");
    let no_html = re_html.replace_all(&no_sup, " ");

    // 3. Normalize section markers ("s. 302", "Sec.302", "Section 302" -> "section 302")
    let lower = no_html.to_lowercase();
    let norm_sec = re_section.replace_all(&lower, "section ");

    // 4. Strip noisy punctuation and collapse whitespace
    let no_punct = re_punct.replace_all(&norm_sec, " ");
    re_ws.replace_all(&no_punct, " ").trim().to_string()
}

/// Normalize a section identifier such as `"Sec. 103(1)"` or `"s.103"` -> `"103(1)"` / `"103"`.
pub fn normalize_section_id(input: &str) -> String {
    static RE_PREFIX: OnceLock<Regex> = OnceLock::new();
    static RE_WS: OnceLock<Regex> = OnceLock::new();
    let re_prefix =
        RE_PREFIX.get_or_init(|| Regex::new(r"(?i)^\s*(?:sec(?:tion)?\.?|s\.)\s*").unwrap());
    let re_ws = RE_WS.get_or_init(|| Regex::new(r"\s+").unwrap());

    let stripped = re_prefix.replace(input, "");
    re_ws.replace_all(&stripped, "").trim().to_lowercase()
}

/// Normalize an Act title by stripping leading `"The "`, trailing edition/language tags,
/// Act-number clauses (e.g. `", 45 of 1860"` -> `"1860"`), and collapsing whitespace/punctuation
/// so official publisher formatting variants compare fairly.
pub fn normalize_act_title(input: &str) -> String {
    static RE_LEAD_THE: OnceLock<Regex> = OnceLock::new();
    static RE_ED_SUFFIX: OnceLock<Regex> = OnceLock::new();
    static RE_ACT_NO: OnceLock<Regex> = OnceLock::new();
    static RE_WS: OnceLock<Regex> = OnceLock::new();
    let re_the = RE_LEAD_THE.get_or_init(|| Regex::new(r"^the\s+").unwrap());
    let re_ed = RE_ED_SUFFIX.get_or_init(|| Regex::new(r"\s+in\s+english(?:\s+\d{4})?$").unwrap());
    let re_act_no = RE_ACT_NO.get_or_init(|| Regex::new(r"\b\d+\s+of\s+(\d{4})\b").unwrap());
    let re_ws = RE_WS.get_or_init(|| Regex::new(r"\s+").unwrap());

    let base = normalize_legal_text(input);
    let no_the = re_the.replace(&base, "");
    let no_act_no = re_act_no.replace_all(&no_the, "$1");
    let no_ed = re_ed.replace(&no_act_no, "");
    re_ws.replace_all(&no_ed, " ").trim().to_string()
}

/// Normalize a citation string such as `"2023  INSC   123"` -> `"2023 insc 123"`.
pub fn normalize_citation(input: &str) -> String {
    static RE_WS: OnceLock<Regex> = OnceLock::new();
    let re_ws = RE_WS.get_or_init(|| Regex::new(r"\s+").unwrap());
    re_ws
        .replace_all(&input.replace(['.', ','], " "), " ")
        .trim()
        .to_lowercase()
}

/// Compute token overlap (recall of reference tokens present in candidate text), in `[0.0, 1.0]`.
pub fn token_overlap_ratio(reference: &str, candidate: &str) -> f64 {
    let ref_norm = normalize_legal_text(reference);
    let cand_norm = normalize_legal_text(candidate);

    let ref_tokens: BTreeSet<&str> = ref_norm.split_whitespace().collect();
    if ref_tokens.is_empty() {
        return 1.0;
    }
    let cand_tokens: BTreeSet<&str> = cand_norm.split_whitespace().collect();

    let matched = ref_tokens.intersection(&cand_tokens).count();
    matched as f64 / ref_tokens.len() as f64
}
