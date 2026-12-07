use std::fs;

use kanso_core::RgbaColor;
use kanso_indexer::{
    FileIndex, MmapSnapshotView, SearchMode, SearchSession, SortOrder, save_snapshot,
};
use kanso_taskbar::{load_custom_order_from_paths, sample_taskbar_entries};
use kanso_ui::layout::compute_layout;
use kanso_ui::{Align, TextStyle, UiNode};
use kanso_win32::{ResourceTimer, sample_process_resources};

#[test]
fn indexer_soa_ram_and_snapshot_storage_stay_within_budget() {
    let index = FileIndex::generate_synthetic(25_000);
    let bd = index.memory_breakdown();
    assert_eq!(bd.entry_count, 25_000);
    assert!(
        bd.bytes_per_entry <= 120.0,
        "SoA RAM budget exceeded: {:.2} B/entry > 120.0",
        bd.bytes_per_entry
    );

    let dir = std::env::temp_dir().join(format!("kanso_budget_snap_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let snap = dir.join("budget.bin");

    let bytes = save_snapshot(&index, &snap).expect("save_snapshot");
    let disk_bpe = bytes as f64 / index.len() as f64;
    assert!(
        disk_bpe <= 110.0,
        "snapshot storage budget exceeded: {:.2} B/entry > 110.0",
        disk_bpe
    );

    let view = MmapSnapshotView::open(&snap).expect("MmapSnapshotView::open");
    assert_eq!(view.entry_count, 25_000);
    drop(view);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn taskbar_order_storage_footprint_is_compact() {
    let dir = std::env::temp_dir().join(format!("kanso_budget_order_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");

    let primary = dir.join("taskbar_order.txt");
    let legacy = dir.join("legacy.txt");
    let entries = sample_taskbar_entries();
    let payload: String = entries.iter().map(|e| format!("{}\n", e.id)).collect();
    fs::write(&primary, &payload).expect("write order");

    let disk_len = fs::metadata(&primary).expect("metadata").len();
    assert!(
        disk_len < 1024,
        "taskbar_order.txt unexpectedly large: {disk_len} B"
    );

    let loaded = load_custom_order_from_paths(&primary, &legacy);
    assert_eq!(loaded.len(), entries.len());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn repeated_layout_and_search_cycles_have_bounded_memory_growth() {
    let index = FileIndex::generate_synthetic(10_000);
    let mut session = SearchSession::new();
    let tree = UiNode::row()
        .size(1920.0, 92.0)
        .justify(Align::SpaceBetween)
        .child(UiNode::row().size(180.0, 52.0).hit_id("left"))
        .child(
            UiNode::row()
                .size(480.0, 52.0)
                .hit_id("center")
                .child(UiNode::label(
                    "Kanso",
                    TextStyle::new(12.0, 600, RgbaColor::rgb(255, 255, 255)),
                )),
        )
        .child(UiNode::row().size(220.0, 52.0).hit_id("right"));

    let timer = ResourceTimer::start();
    for _ in 0..200 {
        let res = compute_layout(&tree, 1920.0, 92.0);
        std::hint::black_box(res.commands.len());
    }
    for _ in 0..100 {
        session.invalidate_cache();
        let rep = session.search(&index, "config", SearchMode::Auto, SortOrder::Relevance, 25, None);
        std::hint::black_box(rep.total_matches);
    }
    let m = timer.finish();
    let snap = sample_process_resources();
    assert!(snap.working_set_bytes > 0);
    assert!(
        m.private_delta_bytes < 64 * 1024 * 1024,
        "unexpected Private Bytes growth across layout+search cycles: {} B",
        m.private_delta_bytes
    );
}
