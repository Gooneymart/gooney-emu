use std::env;
use std::path::PathBuf;

fn main() {
    let obj_dir = if let Ok(custom_path) = env::var("GOONEY_SIM_LIB_DIR") {
        PathBuf::from(custom_path)
    } else {
        PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("manifest directory"))
            .join("../../sim/obj_dir")
    };

    let obj_dir_str = obj_dir
        .to_str()
        .expect("GOONEY_SIM_LIB_DIR must be valid UTF-8");

    println!("cargo:rerun-if-env-changed=GOONEY_SIM_LIB_DIR");
    println!("cargo:rustc-link-search=native={}", obj_dir_str);
    println!("cargo:rustc-link-lib=dylib=gooney_sim");

    #[cfg(target_os = "macos")]
    println!("cargo:rustc-link-lib=c++");
    #[cfg(target_os = "linux")]
    println!("cargo:rustc-link-lib=stdc++");

    // Let the executable find the configured simulator bridge without LD_LIBRARY_PATH.
    #[cfg(target_os = "linux")]
    println!("cargo:rustc-link-arg=-Wl,-rpath,{}", obj_dir_str);

    println!("cargo:rerun-if-changed={}", obj_dir_str);
}
