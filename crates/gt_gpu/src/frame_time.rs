//! Which of Bevy's render diagnostics are a frame's GPU time.
//!
//! Utilization cannot judge headroom: with vsync the GPU idles until the next
//! refresh however close it came to missing it. The time each frame's passes
//! take on the GPU can: the sum of the top-level render passes' `elapsed_gpu`,
//! measured by the timestamp queries (`RenderDiagnosticsPlugin`).

/// `render/<pass>/elapsed_gpu`, one level deep: nested spans are inside their
/// pass, so counting them too would count their time twice.
pub(crate) fn is_pass_gpu_time(path: &str) -> bool {
    path.strip_prefix("render/")
        .and_then(|rest| rest.strip_suffix("/elapsed_gpu"))
        .is_some_and(|pass| !pass.contains('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_top_level_pass_gpu_time_counts() {
        assert!(is_pass_gpu_time("render/main_pass/elapsed_gpu"));
    }

    #[test]
    fn nested_spans_and_cpu_time_do_not() {
        assert!(!is_pass_gpu_time("render/a/b/elapsed_gpu"));
        assert!(!is_pass_gpu_time("render/x/elapsed_cpu"));
        assert!(!is_pass_gpu_time("other/x/elapsed_gpu"));
    }
}
