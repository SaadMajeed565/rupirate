fn main() {
    println!("cargo::rerun-if-changed=database/migrations");
    println!("cargo::rerun-if-changed=database/queue_migrations");
    println!("cargo::rerun-if-changed=database/schedule_migrations");
}
