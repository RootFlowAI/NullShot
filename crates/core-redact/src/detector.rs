use platform_api::{OcrTextBlock, PhysicalRect};
use regex::Regex;
use serde::{Deserialize, Serialize};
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
        cred: Regex::new(r"(?i)\b(?:password|passwd|pwd|secret|api[_-]?key|access[_-]?token|bearer)\s*[:=]\s*\S+")
            .unwrap(),
        cn_id: Regex::new(r"\b[1-9]\d{5}(?:19|20)\d{2}(?:0[1-9]|1[0-2])(?:0[1-9]|[12]\d|3[01])\d{3}[\dXx]\b")
            .unwrap(),
        card: Regex::new(r"\b(?:\d[ -]?){13,19}\b").unwrap(),
        token_candidate: Regex::new(r"\b[A-Za-z0-9_\-]{24,}\b").unwrap(),
    })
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

/// Detects sensitive categories within a single text string.
pub fn detect_sensitive_text(text: &str) -> Vec<(SensitiveCategory, String)> {
    let p = patterns();
    let mut found = Vec::new();

    if let Some(m) = p.api_key.find(text) {
        found.push((SensitiveCategory::ApiKeyOrToken, m.as_str().to_string()));
    }
    if let Some(m) = p.jwt.find(text) {
        found.push((SensitiveCategory::JwtToken, m.as_str().to_string()));
    }
    if let Some(m) = p.email.find(text) {
        found.push((SensitiveCategory::Email, m.as_str().to_string()));
    }
    if let Some(m) = p.phone.find(text) {
        found.push((SensitiveCategory::PhoneNumber, m.as_str().to_string()));
    }
    if let Some(m) = p.ipv4.find(text) {
        found.push((SensitiveCategory::IpAddress, m.as_str().to_string()));
    }
    if let Some(m) = p.cred.find(text) {
        found.push((SensitiveCategory::CredentialField, m.as_str().to_string()));
    }
    if let Some(m) = p.cn_id.find(text) {
        found.push((SensitiveCategory::NationalOrCardId, m.as_str().to_string()));
    } else if let Some(m) = p.card.find(text)
        && looks_like_luhn_card(m.as_str())
    {
        found.push((SensitiveCategory::NationalOrCardId, m.as_str().to_string()));
    }

    if found.is_empty() {
        for m in p.token_candidate.find_iter(text) {
            let s = m.as_str();
            let has_digit = s.bytes().any(|b| b.is_ascii_digit());
            let has_upper = s.bytes().any(|b| b.is_ascii_uppercase());
            let has_lower = s.bytes().any(|b| b.is_ascii_lowercase());
            if has_digit && has_upper && has_lower && shannon_entropy(s) >= 4.2 {
                found.push((SensitiveCategory::HighEntropySecret, s.to_string()));
                break;
            }
        }
    }

    found
}

/// Scans OCR blocks and returns bounding boxes of sensitive items ready for one-click redaction.
pub fn detect_sensitive_blocks(blocks: &[OcrTextBlock], safe_padding_px: i32) -> Vec<SensitiveMatch> {
    let mut matches = Vec::new();
    for block in blocks {
        let hits = detect_sensitive_text(&block.text);
        if let Some((category, snippet)) = hits.into_iter().next() {
            matches.push(SensitiveMatch {
                category,
                snippet,
                rect: block.rect.expanded(safe_padding_px),
            });
        }
    }
    matches
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_keys_emails_phones_and_ips() {
        assert!(!detect_sensitive_text("OPENAI_API_KEY=sk-proj-1234567890abcdef123456").is_empty());
        assert!(!detect_sensitive_text("contact: alice@example.com").is_empty());
        assert!(!detect_sensitive_text("mobile 13812345678").is_empty());
        assert!(!detect_sensitive_text("ssh root@192.168.1.42").is_empty());
        assert!(detect_sensitive_text("Hello world, normal UI button").is_empty());
    }
}
