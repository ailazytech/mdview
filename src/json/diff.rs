//! 兩份 JSON 依路徑比較：物件照鍵對、陣列照索引對。

use std::collections::HashMap;

use super::tree::{Tree, ARRAY, OBJECT, STRING};

pub const SAME: u8 = 0;
pub const CHANGED: u8 = 1;
pub const ADDED: u8 = 2;
pub const REMOVED: u8 = 3;

/// 一邊的標示
pub struct Side {
    /// 每個節點：相同、值不同、只有右邊有、只有左邊有
    pub status: Vec<u8>,
    /// 底下某處有差異（收合時在箭頭旁點一下）
    pub inside: Vec<bool>,
}

/// 一處差異。只有一邊有的時候，另一邊給它應該在的那個上層
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Step { pub left: u32, pub right: u32, pub kind: u8 }

pub struct Diff { pub left: Side, pub right: Side, pub steps: Vec<Step> }

enum Job { Compare(usize, usize), Only(Step) }

fn children(t: &Tree, n: usize) -> impl Iterator<Item = usize> + '_ {
    let end = t.next(n);
    std::iter::successors((n + 1 < end).then_some(n + 1), move |&c| (t.next(c) < end).then(|| t.next(c)))
}

fn same_scalar(a: &Tree, i: usize, b: &Tree, j: usize) -> bool {
    let (x, y) = (a.scalar(i), b.scalar(j));
    x == y || (a.kind(i) == STRING && (x.contains('\\') || y.contains('\\')) && super::tree::unescape(x) == super::tree::unescape(y))
}

fn mark(side: &mut Side, t: &Tree, n: usize, kind: u8) {
    side.status[n..t.next(n)].fill(kind);
    point(side, t, n);
}

/// 上層都記著「裡面有差異」
fn point(side: &mut Side, t: &Tree, n: usize) {
    let mut at = n;
    while let Some(p) = t.parent(at) {
        if side.inside[p] { break; }
        side.inside[p] = true;
        at = p;
    }
}

pub fn compare(a: &Tree, b: &Tree) -> Diff {
    let blank = |t: &Tree| Side { status: vec![SAME; t.len()], inside: vec![false; t.len()] };
    let mut d = Diff { left: blank(a), right: blank(b), steps: Vec::new() };
    let mut jobs = vec![Job::Compare(0, 0)];
    let mut next = Vec::new();
    while let Some(job) = jobs.pop() {
        let (i, j) = match job {
            Job::Only(s) => {
                // 沒有那一邊的只在它應該在的上層記「裡面有差異」
                let (side, t, n, other, u, anchor) = if s.kind == REMOVED { (&mut d.left, a, s.left, &mut d.right, b, s.right) } else { (&mut d.right, b, s.right, &mut d.left, a, s.left) };
                mark(side, t, n as usize, s.kind);
                other.inside[anchor as usize] = true;
                point(other, u, anchor as usize);
                d.steps.push(s);
                continue;
            }
            Job::Compare(i, j) => (i, j),
        };
        let kind = a.kind(i);
        if kind != b.kind(j) || (kind != OBJECT && kind != ARRAY && !same_scalar(a, i, b, j)) {
            mark(&mut d.left, a, i, CHANGED);
            mark(&mut d.right, b, j, CHANGED);
            d.steps.push(Step { left: i as u32, right: j as u32, kind: CHANGED });
            continue;
        }
        let removed = |c: usize| Job::Only(Step { left: c as u32, right: j as u32, kind: REMOVED });
        let added = |c: usize| Job::Only(Step { left: i as u32, right: c as u32, kind: ADDED });
        if kind == OBJECT {
            // 同名的鍵照出現順序一個對一個
            let mut keys: HashMap<String, std::collections::VecDeque<usize>> = HashMap::new();
            for c in children(b, j) { keys.entry(b.key(c).unwrap_or_default()).or_default().push_back(c); }
            let mut used = std::collections::HashSet::new();
            for c in children(a, i) {
                match keys.get_mut(&a.key(c).unwrap_or_default()).and_then(|q| q.pop_front()) {
                    Some(other) => { used.insert(other); next.push(Job::Compare(c, other)); }
                    None => next.push(removed(c)),
                }
            }
            next.extend(children(b, j).filter(|c| !used.contains(c)).map(added));
        } else if kind == ARRAY {
            let mut right = children(b, j);
            for c in children(a, i) { match right.next() { Some(o) => next.push(Job::Compare(c, o)), None => next.push(removed(c)) } }
            next.extend(right.map(added));
        }
        // 後進先出：倒著放，才會照文件順序處理
        while let Some(x) = next.pop() { jobs.push(x); }
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::tree::parse;

    fn run(a: &str, b: &str) -> (Tree, Tree, Diff, Vec<String>) {
        let (a, b) = (parse(a.to_string()).unwrap(), parse(b.to_string()).unwrap());
        let d = compare(&a, &b);
        let list = d.steps.iter().map(|s| match s.kind { CHANGED => format!("改 {}", a.path(s.left as usize)), ADDED => format!("增 {}", b.path(s.right as usize)), _ => format!("刪 {}", a.path(s.left as usize)) }).collect();
        (a, b, d, list)
    }

    #[test] fn changed_added_removed_type_and_length() {
        let (a, b, d, list) = run(r#"{"same":{"x":1},"v":1,"gone":{"g":0},"t":[1],"arr":[1,2,3],"s":"aA"}"#, r#"{"s":"aA","same":{"x":1},"v":2,"t":{"0":1},"arr":[1,2],"new":[5]}"#);
        assert_eq!(list, ["改 $.v", "刪 $.gone", "改 $.t", "刪 $.arr[2]", "增 $.new"]);
        let at = |t: &Tree, p: &str| (0..t.len()).find(|&n| t.path(n) == p).unwrap();
        assert_eq!(d.left.status[at(&a, "$.gone.g")], REMOVED, "整棵都標");
        assert_eq!(d.right.status[at(&b, "$.new[0]")], ADDED);
        assert_eq!((d.left.status[at(&a, "$.v")], d.right.status[at(&b, "$.v")]), (CHANGED, CHANGED));
        assert!(d.left.inside[0] && d.right.inside[0] && d.left.inside[at(&a, "$.arr")]);
        assert!(!d.left.inside[at(&a, "$.same")] && d.left.status[at(&a, "$.same.x")] == SAME);
        assert_eq!(d.left.status[0], SAME);
        // 長度不同的陣列：右邊的陣列只在裡面有點
        assert_eq!(d.right.status[at(&b, "$.arr")], SAME);
    }

    #[test] fn identical_and_root_type() {
        assert!(run("[1,{\"a\":null}]", "[ 1, {\"a\": null} ]").3.is_empty());
        assert_eq!(run("[1]", "{}").3, ["改 $"]);
        assert_eq!(run("[]", "[1,2]").3, ["增 $[0]", "增 $[1]"]);
    }

    #[test] fn deep_does_not_recurse() {
        let deep = |v: u32| format!("{}{v}{}", "[".repeat(50_000), "]".repeat(50_000));
        assert_eq!(run(&deep(1), &deep(2)).2.steps.len(), 1);
    }
}
