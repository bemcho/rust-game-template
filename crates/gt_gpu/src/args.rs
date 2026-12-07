//! Tiny command-line helpers; each crate keeps its own copy.

pub fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|arg| arg == flag)
}
