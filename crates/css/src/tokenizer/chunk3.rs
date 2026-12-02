#[allow(unused_imports)]
use super::*;

pub fn tokenize(input: &str) -> Vec<CssToken> {
    CssTokenizer::new(input).tokenize_all()
}
