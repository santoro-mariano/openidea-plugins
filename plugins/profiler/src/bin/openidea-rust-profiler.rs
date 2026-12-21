#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
include!("../linux.rs");

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
fn main() {
    eprintln!("Rust Profiler requires Linux x86-64.");
    std::process::exit(1);
}
