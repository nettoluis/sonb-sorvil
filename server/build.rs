// Rebuild when a migration is added: `sqlx::migrate!` embeds the directory at
// compile time but cannot track new files on stable Rust by itself.
fn main() {
    println!("cargo:rerun-if-changed=migrations");
}
