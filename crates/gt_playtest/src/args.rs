//! Tiny command-line helpers; each crate keeps its own copy.

pub fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|arg| arg == flag)
}

#[allow(dead_code)] // kept for flags with values; used by later flags
pub fn flag_value(args: &[String], flag: &str) -> Option<String> {
    let at = args.iter().position(|arg| arg == flag)?;
    args.get(at + 1).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flag_value_reads_the_next_argument() {
        assert_eq!(
            flag_value(&["--x".into(), "5".into()], "--x"),
            Some("5".into())
        );
    }

    #[test]
    fn flag_value_is_none_without_a_value() {
        assert_eq!(flag_value(&["--x".into()], "--x"), None);
    }
}
