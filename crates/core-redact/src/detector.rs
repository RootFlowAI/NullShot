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

fn detect_sensitive_ranges(
    text: &str,
    custom_keywords: &[String],
) -> Vec<(SensitiveCategory, Range<usize>, String)> {
    let p = patterns();
    let mut found: Vec<(SensitiveCategory, Range<usize>, String)> = Vec::new();
    let mut push_if_new = |cat: SensitiveCategory, range: Range<usize>, snippet: String| {
        if !found.iter().any(|(_, r, _)| overlaps(r, &range)) {
            found.push((cat, range, snippet));
        }
    };

    for m in p.api_key.find_iter(text) {
        push_if_new(SensitiveCategory::ApiKeyOrToken, m.range(), m.as_str().to_string());
    }
    for m in p.jwt.find_iter(text) {
        push_if_new(SensitiveCategory::JwtToken, m.range(), m.as_str().to_string());
    }
    for m in p.email.find_iter(text) {
        push_if_new(SensitiveCategory::Email, m.range(), m.as_str().to_string());
    }
    for m in p.phone.find_iter(text) {
        push_if_new(SensitiveCategory::PhoneNumber, m.range(), m.as_str().to_string());
    }
    for m in p.ipv4.find_iter(text) {
        push_if_new(SensitiveCategory::IpAddress, m.range(), m.as_str().to_string());
    }
    for cap in p.cred.captures_iter(text) {
        if let Some(val) = cap.get(1) {
            push_if_new(
                SensitiveCategory::CredentialField,
                val.range(),
                val.as_str().to_string(),
            );
        }
    }
    for m in p.cn_id.find_iter(text) {
        push_if_new(SensitiveCategory::NationalOrCardId, m.range(), m.as_str().to_string());
    }
    for m in p.card.find_iter(text) {
        if looks_like_luhn_card(m.as_str()) {
            push_if_new(SensitiveCategory::NationalOrCardId, m.range(), m.as_str().to_string());
        }
    }
    for m in p.token_candidate.find_iter(text) {
        let s = m.as_str();
        let has_digit = s.bytes().any(|b| b.is_ascii_digit());
        let has_upper = s.bytes().any(|b| b.is_ascii_uppercase());
        let has_lower = s.bytes().any(|b| b.is_ascii_lowercase());
        if has_digit && has_upper && has_lower && shannon_entropy(s) >= 4.2 {
            push_if_new(SensitiveCategory::HighEntropySecret, m.range(), s.to_string());
        }
    }

    // Custom case-insensitive keyword matching (works for both ASCII & Chinese!)
    if !custom_keywords.is_empty() {
        let text_lower = text.to_lowercase();
        let same_byte_map = text_lower.len() == text.len();
        for kw in custom_keywords {
            let kw_trimmed = kw.trim();
            if kw_trimmed.is_empty() {
                continue;
            }
            if same_byte_map {
                let needle = kw_trimmed.to_lowercase();
                if needle.is_empty() {
                    continue;
                }
                let mut offset = 0usize;
                while let Some(pos) = text_lower[offset..].find(&needle) {
                    let s = offset + pos;
                    let e = s + needle.len();
                    if text.is_char_boundary(s) && text.is_char_boundary(e) {
                        push_if_new(
                            SensitiveCategory::CustomKeyword,
                            s..e,
                            text[s..e].to_string(),
                        );
                    }
                    offset = e;
                }
            } else {
                // Exact fallback if Unicode case folding changes byte length
                let mut offset = 0usize;
                while let Some(pos) = text[offset..].find(kw_trimmed) {
                    let s = offset + pos;
                    let e = s + kw_trimmed.len();
                    push_if_new(
                        SensitiveCategory::CustomKeyword,
                        s..e,
                        text[s..e].to_string(),
                    );
                    offset = e;
                }
            }
        }
    }

    found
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

/// Scans OCR blocks with optional custom sensitive keywords and returns word-precise bounding boxes.
pub fn detect_sensitive_blocks_with_keywords(
    blocks: &[OcrTextBlock],
    safe_padding_px: i32,
    custom_keywords: &[String],
) -> Vec<SensitiveMatch> {
    let mut matches = Vec::new();
    for block in blocks {
        for (category, range, snippet) in detect_sensitive_ranges(&block.text, custom_keywords) {
            let sub_rect = resolve_sub_rect(block, &range);
            matches.push(SensitiveMatch {
                category,
                snippet,
                rect: sub_rect.expanded(safe_padding_px),
            });
        }
    }
    matches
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
}
