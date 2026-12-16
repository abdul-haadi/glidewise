//! Live check of M3's system-facing parts: a key check with a key that is
//! certainly invalid (expects "refused"; nothing billed), and the Windows
//! checks on this PC (one local test grab, sent nowhere).
fn main() {
    use freefall_app::{keycheck, permissions};
    for p in ["OpenAI", "Anthropic", "Gemini", "OpenRouter"] {
        println!("{p} with an invalid key: {:?}", keycheck::check(p, "freefall-invalid-test-key-000"));
    }
    for c in permissions::checks() {
        println!("{} ok={} {}", c.name, c.ok, c.detail);
    }
}
