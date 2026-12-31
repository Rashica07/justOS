//! Moving the apps of the dock with the pointer: which place an icon is
//! over, and the order it leaves.

use alloc::string::String;
use alloc::vec::Vec;

/// The place, `0..=last`, whose icon's middle is nearest to `x`, for places
/// `step` apart, the first one's middle at `first`.
pub fn place(x: i32, first: i32, step: i32, last: usize) -> usize {
    let n = (x - first + step / 2).div_euclid(step.max(1));
    (n.max(0) as usize).min(last)
}

/// `list` with `key` just before `before` (at the end without it, or when
/// it is not there), taken from where it was if it was there.
pub fn reorder(list: &[String], key: &str, before: Option<&str>) -> Vec<String> {
    let mut out: Vec<String> = list.iter().filter(|k| *k != key).cloned().collect();
    let at = before.and_then(|b| out.iter().position(|k| k == b)).unwrap_or(out.len());
    out.insert(at, String::from(key));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(s: &str) -> Vec<String> {
        s.split(' ').map(String::from).collect()
    }

    #[test]
    fn the_nearest_place() {
        // Icons of 50, 10 apart, the first from 100 to 150.
        let at = |x| place(x, 125, 60, 3);
        assert_eq!([at(-500), at(125), at(154), at(156), at(185), at(305), at(9000)], [0, 0, 0, 1, 1, 3, 3]);
        assert_eq!(place(400, 125, 60, 0), 0);
    }

    #[test]
    fn an_app_moves_and_the_others_keep_their_order() {
        let l = list("a b c d");
        assert_eq!(reorder(&l, "d", Some("a")), list("d a b c"));
        assert_eq!(reorder(&l, "a", Some("d")), list("b c a d"));
        assert_eq!(reorder(&l, "b", None), list("a c d b"));
        // Back where it was, and one that was only running.
        assert_eq!(reorder(&l, "b", Some("c")), l);
        assert_eq!(reorder(&l, "x", Some("b")), list("a x b c d"));
        assert_eq!(reorder(&l, "x", Some("gone")), list("a b c d x"));
    }
}
