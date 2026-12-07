fn main() {
    // stb_image, the C baseline for the GIF benchmarks
    println!("cargo:rerun-if-changed=c/stb_gif.c");
    println!("cargo:rerun-if-changed=c/stb_image.h");
    cc::Build::new()
        .file("c/stb_gif.c")
        .opt_level(3)
        .warnings(false)
        .compile("zune_bench_stb_gif");
}
