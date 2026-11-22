//! Owner: T3. Writes schema/camdeck-bridge-1.schema.json.
#![forbid(unsafe_code)]

fn main() -> std::io::Result<()> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/schema/camdeck-bridge-1.schema.json"
    );
    std::fs::create_dir_all(concat!(env!("CARGO_MANIFEST_DIR"), "/schema"))?;
    std::fs::write(path, camdeck_bridge::proto::schema::schema_json())?;
    println!("wrote {path}");
    Ok(())
}
