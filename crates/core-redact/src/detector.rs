use platform_api::{OcrTextBlock, PhysicalRect};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::ops::Range;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SensitiveCategory {
    ApiKeyOrToken,
    JwtToken,
    Email,
    PhoneNumber,
    IpAddress,
    CredentialField,
    NationalOrCardId,
    HighEntropySecret,
    CustomKeyword,
    ChatAvatar,
    ChatNickname,
}

impl SensitiveCategory {
    pub fn label(&self) -> &'static str {
        match self {
            Self::ApiKeyOrToken => "API Key / Token",
            Self::JwtToken => "JWT Token",
            Self::Email => "Email",
            Self::PhoneNumber => "Phone",
            Self::IpAddress => "IP Address",
            Self::CredentialField => "Password / Secret",
            Self::NationalOrCardId => "ID / Card Number",
            Self::HighEntropySecret => "High-Entropy Secret",
            Self::CustomKeyword => "Custom Keyword",
            Self::ChatAvatar => "Avatar",
            Self::ChatNickname => "Nickname",
        }
    }

    pub fn label_zh(&self) -> &'static str {
        match self {
            Self::ApiKeyOrToken => "API 密钥",
            Self::JwtToken => "Token",
            Self::Email => "邮箱",
            Self::PhoneNumber => "手机号",
            Self::IpAddress => "IP",
            Self::CredentialField => "密码/凭据",
            Self::NationalOrCardId => "证件/卡号",
            Self::HighEntropySecret => "高熵密钥",
            Self::CustomKeyword => "自定义词",
            Self::ChatAvatar => "头像",
            Self::ChatNickname => "昵称",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleMatchMode {
    Keyword,
    Wildcard,
    Regex,
}

impl Default for RuleMatchMode {
    fn default() -> Self {
        Self::Keyword
    }
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomRedactRule {
    pub pattern: String,
    #[serde(default)]
    pub mode: RuleMatchMode,
    #[serde(default)]
    pub case_sensitive: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl CustomRedactRule {
    pub fn keyword(pattern: impl Into<String>) -> Self {
        Self {
            pattern: pattern.into(),
            mode: RuleMatchMode::Keyword,
            case_sensitive: false,
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhitelistEntry {
    pub pattern: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl WhitelistEntry {
    pub fn new(pattern: impl Into<String>) -> Self {
        Self {
            pattern: pattern.into(),
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BuiltinRuleToggles {
    pub api_key: bool,
    pub jwt: bool,
    pub email: bool,
    pub phone: bool,
    pub ip_address: bool,
    pub credential_field: bool,
    pub national_or_card_id: bool,
    pub high_entropy_secret: bool,
}

impl Default for BuiltinRuleToggles {
    fn default() -> Self {
        Self {
            api_key: true,
            jwt: true,
            email: true,
            phone: true,
            ip_address: true,
            credential_field: true,
            national_or_card_id: true,
            high_entropy_secret: true,
        }
    }
}

impl BuiltinRuleToggles {
    pub fn enabled_count(&self) -> usize {
        [
            self.api_key,
            self.jwt,
            self.email,
            self.phone,
            self.ip_address,
            self.credential_field,
            self.national_or_card_id,
            self.high_entropy_secret,
        ]
        .into_iter()
        .filter(|&v| v)
        .count()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct RedactionRuleSet {
    pub custom_rules: Vec<CustomRedactRule>,
    pub whitelist: Vec<WhitelistEntry>,
    pub builtins: BuiltinRuleToggles,
}

impl RedactionRuleSet {
    pub fn enabled_custom_count(&self) -> usize {
        self.custom_rules
            .iter()
            .filter(|r| r.enabled && !r.pattern.trim().is_empty())
            .count()
    }

    pub fn enabled_whitelist_count(&self) -> usize {
        self.whitelist
            .iter()
            .filter(|w| w.enabled && !w.pattern.trim().is_empty())
            .count()
    }

    pub fn needs_unicode_ocr(&self) -> bool {
        self.custom_rules.iter().any(|r| {
            r.enabled
                && !r.pattern.trim().is_empty()
                && (!r.pattern.is_ascii() || r.mode == RuleMatchMode::Regex)
        }) || self
            .whitelist
            .iter()
            .any(|w| w.enabled && !w.pattern.trim().is_empty() && !w.pattern.is_ascii())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EvalSpanStatus {
    Redacted {
        category: SensitiveCategory,
        rule_label: String,
    },
    Whitelisted {
        matched_by: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEvalSpan {
    pub range: Range<usize>,
    pub snippet: String,
    pub status: EvalSpanStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SensitiveMatch {
    pub category: SensitiveCategory,
    pub snippet: String,
    pub rect: PhysicalRect,
}

struct Patterns {
    api_key: Regex,
    jwt: Regex,
    email: Regex,
    phone: Regex,
    ipv4: Regex,
    cred: Regex,
    cn_id: Regex,
    card: Regex,
    token_candidate: Regex,
}

fn patterns() -> &'static Patterns {
    static PATTERNS: OnceLock<Patterns> = OnceLock::new();
    PATTERNS.get_or_init(|| Patterns {
        api_key: Regex::new(
            r"(?i)\b(sk-[a-z0-9_-]{16,}|sk-ant-[a-z0-9_-]{16,}|gh[pousr]_[a-z0-9]{20,}|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{30,}|xox[baprs]-[0-9A-Za-z-]{10,}|pk_live_[0-9A-Za-z]{16,}|rk_live_[0-9A-Za-z]{16,})\b",
        )
        .unwrap(),
        jwt: Regex::new(r"\beyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\b").unwrap(),
        email: Regex::new(r"(?i)\b[A-Z0-9._%+-]+@[A-Z0-9.-]+\.[A-Z]{2,}\b").unwrap(),
        phone: Regex::new(r"\b(?:(?:\+?86[-\s]?)?1[3-9]\d{9}|\+\d{1,3}[-\s]?\d{3,4}[-\s]?\d{4,6})\b")
            .unwrap(),
        ipv4: Regex::new(
            r"\b(?:(?:25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)\.){3}(?:25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)\b",
        )
        .unwrap(),
        // Captures ONLY the secret value in group 1 (leaving "password =" / "API_KEY:" readable!)
        cred: Regex::new(r"(?i)\b(?:password|passwd|pwd|secret|api[_-]?key|access[_-]?token|bearer)\s*[:=]\s*(\S+)")
            .unwrap(),
        cn_id: Regex::new(r"\b[1-9]\d{5}(?:19|20)\d{2}(?:0[1-9]|1[0-2])(?:0[1-9]|[12]\d|3[01])\d{3}[\dXx]\b")
            .unwrap(),
        card: Regex::new(r"\b(?:\d[ -]?){13,19}\b").unwrap(),
        token_candidate: Regex::new(r"\b[A-Za-z0-9_\-]{24,}\b").unwrap(),
    })
}

/// Parses comma / Chinese-comma / semicolon / newline-separated custom sensitive keywords.
pub fn parse_custom_keywords(raw: &str) -> Vec<String> {
    raw.split(|c| matches!(c, ',' | '，' | ';' | '；' | '\n' | '\r'))
        .map(|s| s.trim())
        .filter(|s| s.chars().count() >= 2)
        .map(|s| s.to_string())
        .collect()
}

fn shannon_entropy(s: &str) -> f64 {
    if s.is_empty() {
        return 0.0;
    }
    let mut counts = [0u32; 256];
    for b in s.bytes() {
        counts[b as usize] += 1;
    }
    let len = s.len() as f64;
    counts
        .iter()
        .filter(|&&c| c > 0)
        .map(|&c| {
            let p = c as f64 / len;
            -p * p.log2()
        })
        .sum()
}

fn looks_like_luhn_card(candidate: &str) -> bool {
    let digits: Vec<u32> = candidate
        .chars()
        .filter_map(|c| c.to_digit(10))
        .collect();
    if !(13..=19).contains(&digits.len()) {
        return false;
    }
    let mut sum = 0u32;
    let mut double = false;
    for &d in digits.iter().rev() {
        let mut v = d;
        if double {
            v *= 2;
            if v > 9 {
                v -= 9;
            }
        }
        sum += v;
        double = !double;
    }
    sum % 10 == 0
}

fn overlaps(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

/// Compiles a wildcard pattern (`*` matches non-whitespace token chars, `?` matches 1 char) into a Regex.
fn compile_wildcard_regex(pattern: &str, case_sensitive: bool) -> Result<Regex, regex::Error> {
    let mut out = String::new();
    if !case_sensitive {
        out.push_str("(?i)");
    }
    for ch in pattern.chars() {
        match ch {
            '*' => out.push_str(r#"[^\s,，;；"'\)\]\}>]*"#),
            '?' => out.push_str(r"[^\s]"),
            other => {
                let mut buf = [0u8; 4];
                out.push_str(&regex::escape(other.encode_utf8(&mut buf)));
            }
        }
    }
    Regex::new(&out)
}

/// Validates a custom redaction rule pattern before saving.
pub fn validate_rule_pattern(pattern: &str, mode: RuleMatchMode) -> Result<(), String> {
    let trimmed = pattern.trim();
    if trimmed.is_empty() {
        return Err("规则内容不能为空".into());
    }
    match mode {
        RuleMatchMode::Keyword => Ok(()),
        RuleMatchMode::Wildcard => compile_wildcard_regex(trimmed, false)
            .map(|_| ())
            .map_err(|e| format!("通配符无效：{e}")),
        RuleMatchMode::Regex => Regex::new(trimmed)
            .map(|_| ())
            .map_err(|e| format!("正则语法错误：{e}")),
    }
}

fn find_keyword_ranges(text: &str, needle: &str, case_sensitive: bool) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    if needle.is_empty() {
        return ranges;
    }
    if !case_sensitive {
        let text_lower = text.to_lowercase();
        if text_lower.len() == text.len() {
            let needle_lower = needle.to_lowercase();
            if needle_lower.is_empty() {
                return ranges;
            }
            let mut offset = 0usize;
            while let Some(pos) = text_lower[offset..].find(&needle_lower) {
                let s = offset + pos;
                let e = s + needle_lower.len();
                if text.is_char_boundary(s) && text.is_char_boundary(e) {
                    ranges.push(s..e);
                }
                offset = e;
            }
            return ranges;
        }
    }
    let mut offset = 0usize;
    while let Some(pos) = text[offset..].find(needle) {
        let s = offset + pos;
        let e = s + needle.len();
        if text.is_char_boundary(s) && text.is_char_boundary(e) {
            ranges.push(s..e);
        }
        offset = e;
    }
    ranges
}

/// Evaluates `text` against a full `RedactionRuleSet` (built-in toggles + custom keyword/wildcard/regex
/// rules + whitelist exclusions) and returns sorted non-overlapping spans for both live preview and redaction.
pub fn evaluate_text_with_rules(text: &str, rules: &RedactionRuleSet) -> Vec<TextEvalSpan> {
    let p = patterns();
    let b = &rules.builtins;
    let mut raw_hits: Vec<(SensitiveCategory, Range<usize>, String, String)> = Vec::new();

    let mut push_hit = |cat: SensitiveCategory, range: Range<usize>, snippet: String, label: String| {
        if range.start >= range.end {
            return;
        }
        if !raw_hits.iter().any(|(_, r, _, _)| overlaps(r, &range)) {
            raw_hits.push((cat, range, snippet, label));
        }
    };

    // 1. Enabled built-in detectors
    if b.api_key {
        for m in p.api_key.find_iter(text) {
            push_hit(
                SensitiveCategory::ApiKeyOrToken,
                m.range(),
                m.as_str().to_string(),
                SensitiveCategory::ApiKeyOrToken.label_zh().into(),
            );
        }
    }
    if b.jwt {
        for m in p.jwt.find_iter(text) {
            push_hit(
                SensitiveCategory::JwtToken,
                m.range(),
                m.as_str().to_string(),
                SensitiveCategory::JwtToken.label_zh().into(),
            );
        }
    }
    if b.email {
        for m in p.email.find_iter(text) {
            push_hit(
                SensitiveCategory::Email,
                m.range(),
                m.as_str().to_string(),
                SensitiveCategory::Email.label_zh().into(),
            );
        }
    }
    if b.phone {
        for m in p.phone.find_iter(text) {
            push_hit(
                SensitiveCategory::PhoneNumber,
                m.range(),
                m.as_str().to_string(),
                SensitiveCategory::PhoneNumber.label_zh().into(),
            );
        }
    }
    if b.ip_address {
        for m in p.ipv4.find_iter(text) {
            push_hit(
                SensitiveCategory::IpAddress,
                m.range(),
                m.as_str().to_string(),
                SensitiveCategory::IpAddress.label_zh().into(),
            );
        }
    }
    if b.credential_field {
        for cap in p.cred.captures_iter(text) {
            if let Some(val) = cap.get(1) {
                push_hit(
                    SensitiveCategory::CredentialField,
                    val.range(),
                    val.as_str().to_string(),
                    SensitiveCategory::CredentialField.label_zh().into(),
                );
            }
        }
    }
    if b.national_or_card_id {
        for m in p.cn_id.find_iter(text) {
            push_hit(
                SensitiveCategory::NationalOrCardId,
                m.range(),
                m.as_str().to_string(),
                SensitiveCategory::NationalOrCardId.label_zh().into(),
            );
        }
        for m in p.card.find_iter(text) {
            if looks_like_luhn_card(m.as_str()) {
                push_hit(
                    SensitiveCategory::NationalOrCardId,
                    m.range(),
                    m.as_str().to_string(),
                    SensitiveCategory::NationalOrCardId.label_zh().into(),
                );
            }
        }
    }
    if b.high_entropy_secret {
        for m in p.token_candidate.find_iter(text) {
            let s = m.as_str();
            let has_digit = s.bytes().any(|b| b.is_ascii_digit());
            let has_upper = s.bytes().any(|b| b.is_ascii_uppercase());
            let has_lower = s.bytes().any(|b| b.is_ascii_lowercase());
            if has_digit && has_upper && has_lower && shannon_entropy(s) >= 4.2 {
                push_hit(
                    SensitiveCategory::HighEntropySecret,
                    m.range(),
                    s.to_string(),
                    SensitiveCategory::HighEntropySecret.label_zh().into(),
                );
            }
        }
    }

    // 2. Enabled custom rules (Keyword / Wildcard / Regex)
    for rule in &rules.custom_rules {
        if !rule.enabled {
            continue;
        }
        let pat = rule.pattern.trim();
        if pat.is_empty() {
            continue;
        }
        match rule.mode {
            RuleMatchMode::Keyword => {
                for r in find_keyword_ranges(text, pat, rule.case_sensitive) {
                    let snip = text[r.clone()].to_string();
                    push_hit(
                        SensitiveCategory::CustomKeyword,
                        r,
                        snip,
                        format!("自定义·关键词 ({pat})"),
                    );
                }
            }
            RuleMatchMode::Wildcard => {
                if let Ok(re) = compile_wildcard_regex(pat, rule.case_sensitive) {
                    for m in re.find_iter(text) {
                        if !m.as_str().is_empty() {
                            push_hit(
                                SensitiveCategory::CustomKeyword,
                                m.range(),
                                m.as_str().to_string(),
                                format!("自定义·通配符 ({pat})"),
                            );
                        }
                    }
                }
            }
            RuleMatchMode::Regex => {
                let re_pat = if rule.case_sensitive {
                    pat.to_string()
                } else {
                    format!("(?i){pat}")
                };
                if let Ok(re) = Regex::new(&re_pat) {
                    for m in re.find_iter(text) {
                        if !m.as_str().is_empty() {
                            push_hit(
                                SensitiveCategory::CustomKeyword,
                                m.range(),
                                m.as_str().to_string(),
                                format!("自定义·正则 ({pat})"),
                            );
                        }
                    }
                }
            }
        }
    }

    // 3. Whitelist check: any hit whose snippet or text span matches an enabled whitelist entry is exempted!
    let active_wl: Vec<&str> = rules
        .whitelist
        .iter()
        .filter(|w| w.enabled)
        .map(|w| w.pattern.trim())
        .filter(|s| !s.is_empty())
        .collect();

    let mut wl_ranges: Vec<(Range<usize>, &str)> = Vec::new();
    for &wl in &active_wl {
        for r in find_keyword_ranges(text, wl, false) {
            wl_ranges.push((r, wl));
        }
    }

    let mut spans: Vec<TextEvalSpan> = raw_hits
        .into_iter()
        .map(|(cat, range, snippet, rule_label)| {
            let snippet_lower = snippet.to_lowercase();
            let exempted_by = active_wl
                .iter()
                .copied()
                .find(|wl| {
                    let wl_lower = wl.to_lowercase();
                    snippet_lower == wl_lower || snippet_lower.contains(&wl_lower)
                })
                .or_else(|| {
                    wl_ranges
                        .iter()
                        .find(|(wr, _)| overlaps(wr, &range))
                        .map(|(_, wl)| *wl)
                });
            if let Some(wl) = exempted_by {
                TextEvalSpan {
                    range,
                    snippet,
                    status: EvalSpanStatus::Whitelisted {
                        matched_by: wl.to_string(),
                    },
                }
            } else {
                TextEvalSpan {
                    range,
                    snippet,
                    status: EvalSpanStatus::Redacted {
                        category: cat,
                        rule_label,
                    },
                }
            }
        })
        .collect();

    spans.sort_by_key(|s| s.range.start);
    spans
}

fn detect_sensitive_ranges(
    text: &str,
    custom_keywords: &[String],
) -> Vec<(SensitiveCategory, Range<usize>, String)> {
    let rules = RedactionRuleSet {
        custom_rules: custom_keywords
            .iter()
            .map(|k| CustomRedactRule::keyword(k.clone()))
            .collect(),
        whitelist: Vec::new(),
        builtins: BuiltinRuleToggles::default(),
    };
    evaluate_text_with_rules(text, &rules)
        .into_iter()
        .filter_map(|span| match span.status {
            EvalSpanStatus::Redacted { category, .. } => Some((category, span.range, span.snippet)),
            EvalSpanStatus::Whitelisted { .. } => None,
        })
        .collect()
}

/// Detects sensitive categories within a single text string.
pub fn detect_sensitive_text(text: &str) -> Vec<(SensitiveCategory, String)> {
    detect_sensitive_ranges(text, &[])
        .into_iter()
        .map(|(cat, _, s)| (cat, s))
        .collect()
}

/// Resolves the exact pixel sub-rectangle for a UTF-8 byte range inside `block`.
/// Prefers Vision's exact `OcrWordSpan` boxes; gracefully falls back to proportional width interpolation.
pub(crate) fn resolve_sub_rect(block: &OcrTextBlock, range: &Range<usize>) -> PhysicalRect {
    let u16_start = block.text[..range.start].encode_utf16().count();
    let u16_end = block.text[..range.end].encode_utf16().count();

    if !block.spans.is_empty() {
        let mut union_rect: Option<PhysicalRect> = None;
        for sp in &block.spans {
            if sp.start_utf16 < u16_end && u16_start < sp.end_utf16 {
                // If the sensitive match is only a slice INSIDE a single span (e.g. a keyword inside a CJK phrase),
                // proportionally slice that span's width so we don't redact surrounding characters!
                let sp_len = sp.end_utf16.saturating_sub(sp.start_utf16).max(1);
                let ov_start = u16_start.max(sp.start_utf16) - sp.start_utf16;
                let ov_end = u16_end.min(sp.end_utf16) - sp.start_utf16;
                let sub = if ov_start > 0 || ov_end < sp_len {
                    let f0 = ov_start as f32 / sp_len as f32;
                    let f1 = ov_end as f32 / sp_len as f32;
                    let sx = sp.rect.x + (sp.rect.width as f32 * f0).floor() as i32;
                    let sw = ((sp.rect.width as f32 * (f1 - f0)).ceil() as u32).max(4);
                    PhysicalRect::new(sx, sp.rect.y, sw, sp.rect.height)
                } else {
                    sp.rect
                };
                union_rect = Some(match union_rect {
                    Some(acc) => acc.union(&sub),
                    None => sub,
                });
            }
        }
        if let Some(r) = union_rect {
            return r;
        }
    }

    // Proportional fallback when word spans are absent
    let weight = |s: &str| -> f32 {
        s.chars()
            .map(|c| if c.is_ascii() { 1.0 } else { 1.8 })
            .sum()
    };
    let total_w = weight(&block.text).max(1.0);
    let prefix_w = weight(&block.text[..range.start]);
    let match_w = weight(&block.text[range.start..range.end]).max(0.5);
    let f0 = (prefix_w / total_w).clamp(0.0, 1.0);
    let f1 = ((prefix_w + match_w) / total_w).clamp(f0, 1.0);
    let sx = block.rect.x + (block.rect.width as f32 * f0).floor() as i32;
    let sw = ((block.rect.width as f32 * (f1 - f0)).ceil() as u32).max(6);
    PhysicalRect::new(sx, block.rect.y, sw, block.rect.height)
}

/// Scans OCR blocks with a full `RedactionRuleSet` (custom keyword/wildcard/regex + whitelist + built-in toggles).
pub fn detect_sensitive_blocks_with_rules(
    blocks: &[OcrTextBlock],
    safe_padding_px: i32,
    rules: &RedactionRuleSet,
) -> Vec<SensitiveMatch> {
    let mut matches = Vec::new();
    for block in blocks {
        for span in evaluate_text_with_rules(&block.text, rules) {
            if let EvalSpanStatus::Redacted { category, .. } = span.status {
                let sub_rect = resolve_sub_rect(block, &span.range);
                matches.push(SensitiveMatch {
                    category,
                    snippet: span.snippet,
                    rect: sub_rect.expanded(safe_padding_px),
                });
            }
        }
    }
    matches
}

/// Scans OCR blocks with optional custom sensitive keywords and returns word-precise bounding boxes.
pub fn detect_sensitive_blocks_with_keywords(
    blocks: &[OcrTextBlock],
    safe_padding_px: i32,
    custom_keywords: &[String],
) -> Vec<SensitiveMatch> {
    let rules = RedactionRuleSet {
        custom_rules: custom_keywords
            .iter()
            .map(|k| CustomRedactRule::keyword(k.clone()))
            .collect(),
        whitelist: Vec::new(),
        builtins: BuiltinRuleToggles::default(),
    };
    detect_sensitive_blocks_with_rules(blocks, safe_padding_px, &rules)
}

/// Scans OCR blocks and returns word-precise bounding boxes of sensitive items ready for one-click redaction.
pub fn detect_sensitive_blocks(blocks: &[OcrTextBlock], safe_padding_px: i32) -> Vec<SensitiveMatch> {
    detect_sensitive_blocks_with_keywords(blocks, safe_padding_px, &[])
}

#[cfg(test)]
mod tests {
    use super::*;
    use platform_api::OcrWordSpan;

    #[test]
    fn detects_keys_emails_phones_and_ips() {
        assert!(!detect_sensitive_text("OPENAI_API_KEY=sk-proj-1234567890abcdef123456").is_empty());
        assert!(!detect_sensitive_text("contact: alice@example.com").is_empty());
        assert!(!detect_sensitive_text("mobile 13812345678").is_empty());
        assert!(!detect_sensitive_text("ssh root@192.168.1.42").is_empty());
        assert!(detect_sensitive_text("Hello world, normal UI button").is_empty());
    }

    #[test]
    fn word_precise_redaction_only_covers_secret_token() {
        let text = "Email: alice@example.com | Role: Admin".to_string();
        let email_start = text.find("alice@example.com").unwrap();
        let email_end = email_start + "alice@example.com".len();
        let block = OcrTextBlock {
            text,
            rect: PhysicalRect::new(0, 10, 400, 24),
            confidence: 0.99,
            spans: vec![
                OcrWordSpan {
                    start_utf16: 0,
                    end_utf16: 5,
                    rect: PhysicalRect::new(0, 10, 50, 24),
                },
                OcrWordSpan {
                    start_utf16: email_start,
                    end_utf16: email_end,
                    rect: PhysicalRect::new(65, 10, 160, 24),
                },
                OcrWordSpan {
                    start_utf16: 27,
                    end_utf16: 31,
                    rect: PhysicalRect::new(250, 10, 45, 24),
                },
            ],
        };
        let hits = detect_sensitive_blocks(&[block], 2);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].snippet, "alice@example.com");
        assert_eq!(hits[0].rect, PhysicalRect::new(63, 8, 164, 28));
    }

    #[test]
    fn custom_keywords_match_chinese_and_english() {
        let block = OcrTextBlock {
            text: "公司机密项目：青衫核心代码 internal.corp".into(),
            rect: PhysicalRect::new(0, 0, 360, 24),
            confidence: 0.98,
            spans: Vec::new(),
        };
        let kws = parse_custom_keywords("青衫, internal.corp");
        let hits = detect_sensitive_blocks_with_keywords(&[block], 0, &kws);
        assert_eq!(hits.len(), 2);
        assert!(hits[0].rect.width < 120);
        assert!(hits[1].rect.x > 160);
    }

    #[test]
    fn ruleset_supports_wildcard_regex_whitelist_and_builtin_toggles() {
        let mut rules = RedactionRuleSet::default();
        rules.custom_rules.push(CustomRedactRule {
            pattern: "*.internal.corp".into(),
            mode: RuleMatchMode::Wildcard,
            case_sensitive: false,
            enabled: true,
        });
        rules.custom_rules.push(CustomRedactRule {
            pattern: r"ORD-\d{6}".into(),
            mode: RuleMatchMode::Regex,
            case_sensitive: true,
            enabled: true,
        });
        rules.whitelist.push(WhitelistEntry::new("127.0.0.1"));
        rules.whitelist.push(WhitelistEntry::new("rootflowai.com"));
        rules.builtins.phone = false;

        let sample = "访问 api.internal.corp 工单 ORD-123456 忽略 ord-999999，本地 127.0.0.1，官网 support@rootflowai.com，手机 13812345678，内网 10.0.1.8";
        let spans = evaluate_text_with_rules(sample, &rules);

        let redacted: Vec<&str> = spans
            .iter()
            .filter_map(|s| match &s.status {
                EvalSpanStatus::Redacted { .. } => Some(s.snippet.as_str()),
                _ => None,
            })
            .collect();
        let whitelisted: Vec<&str> = spans
            .iter()
            .filter_map(|s| match &s.status {
                EvalSpanStatus::Whitelisted { .. } => Some(s.snippet.as_str()),
                _ => None,
            })
            .collect();

        assert_eq!(redacted, vec!["api.internal.corp", "ORD-123456", "10.0.1.8"]);
        assert_eq!(whitelisted, vec!["127.0.0.1", "support@rootflowai.com"]);
        assert!(validate_rule_pattern("[unclosed", RuleMatchMode::Regex).is_err());
        assert!(validate_rule_pattern(r"ORD-\d{6}", RuleMatchMode::Regex).is_ok());
    }
}
