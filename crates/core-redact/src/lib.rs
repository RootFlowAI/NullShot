pub mod algorithms;
pub mod detector;
pub mod padding;

pub use algorithms::{
    RedactionMode, RedactionOptions, RedactionRegion, apply_redaction, apply_redactions,
    render_redaction_patch,
};
pub use detector::{SensitiveCategory, SensitiveMatch, detect_sensitive_blocks, detect_sensitive_text};
pub use padding::{expand_with_ocr_guard, sanitize_redaction_rect};
