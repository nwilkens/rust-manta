use std::{
    env,
    fs::File,
    path::Path,
};
use progenitor::{GenerationSettings, Generator, InterfaceStyle, TagStyle};

fn main() {
    let src = "./manta-minimal.yaml";
    println!("cargo:rerun-if-changed={}", src);
    
    let file = File::open(src).expect("Failed to open OpenAPI spec file");
    let spec: openapiv3::OpenAPI = serde_yaml::from_reader(file)
        .expect("Failed to parse OpenAPI YAML spec");
    
    // Configure Progenitor with builder interface for better ergonomics
    let mut binding = GenerationSettings::default();
    let settings = binding
        .with_interface(InterfaceStyle::Builder)
        .with_tag(TagStyle::Separate);
    
    let mut generator = Generator::new(settings);
    
    let tokens = generator.generate_tokens(&spec)
        .expect("Failed to generate Rust code from OpenAPI spec");
    
    let ast = syn::parse2(tokens)
        .expect("Failed to parse generated tokens");
    
    let content = prettyplease::unparse(&ast);
    
    let mut out_file = Path::new(&env::var("OUT_DIR").unwrap()).to_path_buf();
    out_file.push("codegen.rs");
    
    std::fs::write(out_file, content)
        .expect("Failed to write generated code to output directory");
}