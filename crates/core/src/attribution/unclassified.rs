//! '분류 안 됨' 항목: 주인 위치가 자기·하위에 하나도 없고 부모는 그렇지 않은 최대 무주인 노드.

use std::collections::HashMap;

use super::Owner;
use crate::scan::{NodeId, NodeKind, Scan};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnclassifiedItem {
    /// The folder, or for a loose-file item the parent folder.
    pub node: NodeId,
    /// true = "{parent} 안의 파일 n개".
    pub loose_files: bool,
    /// Allocated bytes.
    pub bytes: u64,
    /// File nodes counted.
    pub files: u64,
    /// Max FILETIME of those files; 0 = unknown.
    pub modified: u64,
}

const OWNED: u8 = 1;
const ANCESTOR: u8 = 2;
const NONE: u32 = u32::MAX;

/// Items whose bytes sum to `scanned_allocated - Σ owner.bytes` (owner bytes are the leaves under
/// owner location nodes). Sorted by bytes desc, then node asc; no 0-byte items. O(nodes).
pub fn unclassified_items(scan: &Scan, owners: &[Owner]) -> Vec<UnclassifiedItem> {
    let n = scan.nodes.len();
    let mut mark = vec![0u8; n];
    for l in owners.iter().flat_map(|o| &o.locations) {
        mark[l.node as usize] |= OWNED;
        let mut p = scan.nodes[l.node as usize].parent;
        while let Some(a) = p {
            if mark[a as usize] & ANCESTOR != 0 {
                break;
            }
            mark[a as usize] |= ANCESTOR;
            p = scan.nodes[a as usize].parent;
        }
    }
    let mut items: Vec<UnclassifiedItem> = Vec::new();
    let mut loose: HashMap<NodeId, u32> = HashMap::new();
    // item index each node's files count toward; children have larger ids than their parent
    let mut item_of = vec![NONE; n];
    let mut inside = vec![false; n];
    for i in 0..n {
        let node = &scan.nodes[i];
        let parent = node.parent.map(|p| p as usize);
        inside[i] = mark[i] & OWNED != 0 || parent.is_some_and(|p| inside[p]);
        let mut it = parent.map_or(NONE, |p| item_of[p]);
        if it == NONE && !inside[i] && mark[i] & ANCESTOR == 0 {
            // maximal unowned: root with nothing owned, or a child of an ancestor of an owned node
            it = match (node.kind, parent) {
                (NodeKind::File | NodeKind::Link, Some(p)) => *loose.entry(p as NodeId).or_insert_with(|| {
                    items.push(UnclassifiedItem { node: p as NodeId, loose_files: true, bytes: 0, files: 0, modified: 0 });
                    (items.len() - 1) as u32
                }),
                _ => {
                    items.push(UnclassifiedItem { node: i as NodeId, loose_files: false, bytes: node.allocated, files: 0, modified: 0 });
                    (items.len() - 1) as u32
                }
            };
            if items[it as usize].loose_files {
                items[it as usize].bytes += node.allocated;
            }
        }
        item_of[i] = it;
        if it != NONE && node.kind == NodeKind::File {
            let item = &mut items[it as usize];
            item.files += 1;
            item.modified = item.modified.max(node.modified);
        }
    }
    items.retain(|i| i.bytes > 0);
    items.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.node.cmp(&b.node)));
    items
}

/// First `n` items, plus how many are left and their total bytes.
pub fn top_items(items: &[UnclassifiedItem], n: usize) -> (&[UnclassifiedItem], usize, u64) {
    let (top, rest) = items.split_at(n.min(items.len()));
    (top, rest.len(), rest.iter().map(|i| i.bytes).sum())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attribution::{Location, Owner, OwnerKind};
    use crate::scan::{Node, NodeId, NodeKind, Scan};
    use crate::volume::VolumeInfo;
    use std::path::PathBuf;
    use std::time::SystemTime;

    struct T(Vec<Node>);

    impl T {
        fn new() -> T {
            T(vec![Node { name: "".into(), parent: None, is_dir: true, kind: NodeKind::Dir, logical: 0, allocated: 0, modified: 0, children: vec![] }])
        }
        fn add(&mut self, parent: NodeId, kind: NodeKind, allocated: u64, modified: u64) -> NodeId {
            let id = self.0.len() as NodeId;
            self.0.push(Node { name: format!("n{id}").into(), parent: Some(parent), is_dir: kind == NodeKind::Dir, kind, logical: 0, allocated, modified, children: vec![] });
            self.0[parent as usize].children.push(id);
            id
        }
        fn dir(&mut self, parent: NodeId) -> NodeId {
            self.add(parent, NodeKind::Dir, 0, 0)
        }
        fn file(&mut self, parent: NodeId, allocated: u64, modified: u64) -> NodeId {
            self.add(parent, NodeKind::File, allocated, modified)
        }
        fn scan(mut self) -> Scan {
            for i in (1..self.0.len()).rev() {
                let (p, a) = (self.0[i].parent.unwrap() as usize, self.0[i].allocated);
                self.0[p].allocated += a;
            }
            Scan {
                nodes: self.0,
                skipped: vec![],
                volume: VolumeInfo { total: 0, free: 0, cluster_size: 4096 },
                root_path: PathBuf::from("C:\\"),
                finished_at: SystemTime::now(),
                mft: 0,
                is_volume_root: true,
            }
        }
    }

    fn owner(locs: &[(NodeId, u64)]) -> Owner {
        let locations = locs
            .iter()
            .map(|&(node, bytes)| Location {
                node,
                bytes,
                removable: 0,
                user_data: 0,
                virtual_disk: 0,
                removable_reasons: vec![],
                removable_roots: vec![],
                user_data_roots: vec![],
                in_install_dir: false,
                evidence: String::new(),
                backup_whole: false,
            })
            .collect::<Vec<_>>();
        Owner {
            id: 0,
            kind: OwnerKind::Program,
            name: String::new(),
            evidence: String::new(),
            bytes: locations.iter().map(|l| l.bytes).sum(),
            removable: 0,
            user_data: 0,
            last_played: None,
            app_source: None,
            steam_appid: None,
            playtime_min: None,
            uninstall: None,
            uninstall_key: None,
            locations,
            shared_name: false,
            key: String::new(),
            dev_project: None,
            dev_tool: None,
        }
    }

    fn check_sum(s: &Scan, owners: &[Owner], items: &[UnclassifiedItem]) {
        let owned: u64 = owners.iter().map(|o| o.bytes).sum();
        assert_eq!(items.iter().map(|i| i.bytes).sum::<u64>(), s.scanned_allocated() - owned);
    }

    #[test]
    fn sum_matches_unclassified_with_nested_owner() {
        let mut t = T::new();
        let proj = t.dir(Scan::ROOT);
        t.file(proj, 100, 1);
        let target = t.dir(proj);
        t.file(target, 500, 1);
        let loose_dir = t.dir(Scan::ROOT);
        t.file(loose_dir, 70, 5);
        t.file(Scan::ROOT, 30, 7);
        t.file(Scan::ROOT, 20, 9);
        let s = t.scan();
        let owners = vec![owner(&[(proj, 100)]), owner(&[(target, 500)])];
        let items = unclassified_items(&s, &owners);
        check_sum(&s, &owners, &items);
        assert_eq!(items.len(), 2);
        assert_eq!((items[0].node, items[0].loose_files, items[0].bytes, items[0].files, items[0].modified), (loose_dir, false, 70, 1, 5));
        assert_eq!((items[1].node, items[1].loose_files, items[1].bytes, items[1].files, items[1].modified), (Scan::ROOT, true, 50, 2, 9));
    }

    #[test]
    fn loose_files_grouped_per_parent() {
        let mut t = T::new();
        let folder = t.dir(Scan::ROOT);
        let owned = t.dir(folder);
        t.file(owned, 1000, 1);
        t.file(folder, 10, 3);
        t.file(folder, 20, 8);
        t.file(folder, 30, 4);
        let s = t.scan();
        let owners = vec![owner(&[(owned, 1000)])];
        let items = unclassified_items(&s, &owners);
        check_sum(&s, &owners, &items);
        assert_eq!(items.len(), 1);
        let i = &items[0];
        assert_eq!((i.node, i.loose_files, i.files, i.bytes, i.modified), (folder, true, 3, 60, 8));
    }

    #[test]
    fn no_owners_gives_root_item() {
        let mut t = T::new();
        let d = t.dir(Scan::ROOT);
        t.file(d, 40, 2);
        t.file(Scan::ROOT, 60, 3);
        let s = t.scan();
        let items = unclassified_items(&s, &[]);
        check_sum(&s, &[], &items);
        assert_eq!(items.len(), 1);
        assert_eq!((items[0].node, items[0].loose_files, items[0].files, items[0].modified), (Scan::ROOT, false, 2, 3));
    }

    #[test]
    fn skips_zero_byte_and_counts_only_files() {
        let mut t = T::new();
        let owned = t.dir(Scan::ROOT);
        t.file(owned, 5, 0);
        let d = t.dir(Scan::ROOT);
        t.add(d, NodeKind::Denied, 0, 9);
        t.add(d, NodeKind::Link, 0, 9);
        t.file(d, 0, 0);
        t.file(d, 10, 0);
        let empty = t.dir(Scan::ROOT);
        t.file(empty, 0, 4);
        let s = t.scan();
        let owners = vec![owner(&[(owned, 5)])];
        let items = unclassified_items(&s, &owners);
        check_sum(&s, &owners, &items);
        assert_eq!(items.len(), 1);
        assert_eq!((items[0].node, items[0].files, items[0].bytes, items[0].modified), (d, 2, 10, 0));
        assert!(items.iter().all(|i| i.bytes > 0));
    }

    #[test]
    fn owned_file_location_inside_unowned_folder() {
        let mut t = T::new();
        let d = t.dir(Scan::ROOT);
        let f = t.file(d, 100, 1);
        t.file(d, 7, 2);
        let s = t.scan();
        let owners = vec![owner(&[(f, 100)])];
        let items = unclassified_items(&s, &owners);
        check_sum(&s, &owners, &items);
        assert_eq!((items.len(), items[0].node, items[0].loose_files, items[0].bytes), (1, d, true, 7));
    }

    #[test]
    fn top_items_splits_rest() {
        let items: Vec<UnclassifiedItem> =
            (0..25u64).map(|i| UnclassifiedItem { node: i as NodeId, loose_files: false, bytes: 100 - i, files: 1, modified: 0 }).collect();
        let (top, k, rest) = top_items(&items, 20);
        assert_eq!(top.len(), 20);
        assert_eq!(k, 5);
        assert_eq!(rest, items[20..].iter().map(|i| i.bytes).sum::<u64>());
        let (top, k, rest) = top_items(&items[..3], 20);
        assert_eq!((top.len(), k, rest), (3, 0, 0));
    }
}
