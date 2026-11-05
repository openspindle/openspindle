//! OpenCASCADE, built once per target folder from occt-sys's source (static, no visualisation
//! drivers), and the cxx bridge to it (src/occt.cpp).

/// The toolkits the bridge calls into, each before the ones it uses (GNU linkers read them in order).
const TOOLKITS: &[&str] = &[
    "TKDESTEP",
    "TKXCAF",
    "TKVCAF",
    "TKV3d",
    "TKService",
    "TKCAF",
    "TKLCAF",
    "TKCDF",
    "TKXSBase",
    "TKDE",
    "TKMesh",
    "TKShHealing",
    "TKBool",
    "TKBO",
    "TKFillet",
    "TKOffset",
    "TKPrim",
    "TKHLR",
    "TKTopAlgo",
    "TKGeomAlgo",
    "TKBRep",
    "TKGeomBase",
    "TKG3d",
    "TKG2d",
    "TKMath",
    "TKernel",
];

fn main() {
    occt_sys::build_occt();
    let occt = occt_sys::occt_path();
    cxx_build::bridge("src/occt.rs")
        .file("src/occt.cpp")
        .include(occt.join("include"))
        .std("c++17")
        .flag_if_supported("-Wno-deprecated-declarations")
        .compile("openspindle_occt");
    println!("cargo:rustc-link-search=native={}", occt.join("lib").display());
    for toolkit in TOOLKITS {
        println!("cargo:rustc-link-lib=static={toolkit}");
    }
    for changed in ["src/occt.rs", "src/occt.cpp", "include/occt.h"] {
        println!("cargo:rerun-if-changed={changed}");
    }
}
