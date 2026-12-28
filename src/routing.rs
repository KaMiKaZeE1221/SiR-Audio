//! Decides which processes to capture.
use std::collections::HashMap;

/// Capturing a process also captures everything it started. If both a parent
/// and its child play sound, capturing both would play the child twice, so only
/// the topmost one is kept.
///
/// `apps` maps pid to creation time; `parents` maps every pid to its parent.
pub fn capture_roots(apps: &HashMap<u32, u64>, parents: &HashMap<u32, u32>) -> Vec<u32> {
    let mut roots: Vec<u32> = apps
        .iter()
        .filter(|(&pid, &born)| {
            let mut at = pid;
            for _ in 0..64 {
                match parents.get(&at) {
                    Some(&up) if up != 0 && up != at => at = up,
                    _ => return true,
                }
                // Windows reuses pids: a "parent" younger than its child is a stranger.
                if at != pid && apps.get(&at).is_some_and(|&t| t <= born) {
                    return false;
                }
            }
            true
        })
        .map(|(&pid, _)| pid)
        .collect();
    roots.sort_unstable();
    roots
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn child_of_a_captured_app_is_skipped() {
        let apps = HashMap::from([(10, 1), (30, 3), (40, 4)]);
        // 30 is a grandchild of 10; 40 is unrelated.
        let parents = HashMap::from([(30, 20), (20, 10), (10, 1), (40, 1)]);
        assert_eq!(capture_roots(&apps, &parents), vec![10, 40]);
    }

    #[test]
    fn reused_pids_and_loops_do_not_hide_an_app() {
        let apps = HashMap::from([(10, 9), (30, 3)]);
        assert_eq!(capture_roots(&apps, &HashMap::from([(30, 10)])), vec![10, 30]);
        let looped = HashMap::from([(30, 50), (50, 30)]);
        assert_eq!(capture_roots(&HashMap::from([(30, 3)]), &looped).len(), 1);
    }
}
