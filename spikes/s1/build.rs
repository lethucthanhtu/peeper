// Does nothing unless the `segment-heap` feature is on (Task 11 Step 4).
// With it, embeds an app manifest whose only setting is `<heapType>SegmentHeap</heapType>`,
// so a comparison against the default build isolates the allocator (no DPI or code page change).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(feature = "segment-heap")]
    {
        use embed_manifest::{embed_manifest, empty_manifest, manifest::HeapType};
        if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
            embed_manifest(empty_manifest().heap_type(HeapType::SegmentHeap))
                .expect("unable to embed the segment-heap manifest");
        }
    }
}
