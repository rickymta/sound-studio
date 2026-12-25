fn main() {
    println!("cargo::rerun-if-changed=cpp");
    cc::Build::new()
        .cpp(true)
        .std("c++14")
        .file("cpp/shim.cpp")
        .include("cpp/vendor")
        .define("NDEBUG", None)
        // Unoptimised, this is too slow for real time, so debug builds of the app need it too.
        .opt_level(2)
        // Nothing in the vendored headers is ours to fix.
        .warnings(false)
        .compile("pitch_shim");
}
