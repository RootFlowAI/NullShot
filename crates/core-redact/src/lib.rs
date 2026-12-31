pub mod algorithms;
pub mod chat_privacy;
pub mod detector;
pub mod padding;

pub use algorithms::{
    RedactionMode, RedactionOptions, RedactionRegion, apply_redaction, apply_redactions,
    render_redaction_patch, render_redaction_patch_with_exclusions,
};
pub use chat_privacy::detect_chat_avatars_and_nicknames;
pub use detector::{
    BuiltinRuleToggles, CustomRedactRule, EvalSpanStatus, RedactionRuleSet, RuleMatchMode,
    SensitiveCategory, SensitiveMatch, TextEvalSpan, WhitelistEntry, detect_sensitive_blocks,
    detect_sensitive_blocks_with_keywords, detect_sensitive_blocks_with_rules,
    detect_sensitive_text, evaluate_text_with_rules, parse_custom_keywords, validate_rule_pattern,
};
pub use padding::{expand_over_clipped_ink_pixels, expand_with_ocr_guard, sanitize_redaction_rect};
