use super::*;

#[test]
fn a_typst_formula_should_render_as_a_png_with_visible_ink() {
    let rendering = render("$ sum_(k=1)^n k = frac(n(n+1), 2) $", None).expect("valid Typst");
    let png = image::load_from_memory_with_format(&rendering.png, image::ImageFormat::Png).expect("a PNG");
    assert!(png.to_rgb8().pixels().any(|pixel| pixel.0.iter().all(|&channel| channel < 128)));
}

#[test]
fn a_typst_preview_cancelled_after_compiling_should_skip_rasterization() {
    let compiling = std::cell::Cell::new(true);
    let result = render_current("$ x^2 $", None, || compiling.replace(false));
    assert!(matches!(result, Err(RenderError::Cancelled)));
}

#[test]
fn a_typst_snippet_should_report_a_compile_error() {
    assert!(
        matches!(render("#unknown-function()", None), Err(RenderError::Diagnostics(message)) if message.contains("unknown-function"))
    );
}

#[test]
fn a_typst_snippet_should_have_no_access_to_files() {
    let cache = tempfile::tempdir().expect("package cache");
    assert!(
        matches!(render("#read(\"Cargo.toml\")", Some(cache.path())), Err(RenderError::Diagnostics(message)) if message.contains("access denied"))
    );
}

#[test]
fn a_wide_typst_page_should_keep_its_full_resolution_when_it_fits() {
    let render = render("#set page(width: 2000pt, height: 80pt)\nWide page", None).expect("a wide PNG");
    assert_eq!((render.width, render.height), (2000.0, 80.0));
}

#[test]
fn a_very_wide_typst_page_should_scale_to_the_longest_image_side() {
    let render = render("#set page(width: 20000pt, height: 500pt)\nWide page", None).expect("a scaled PNG");
    assert_eq!((render.width, render.height), (4096.0, 102.5));
}

#[test]
fn a_large_square_typst_page_should_fit_the_pixel_budget() {
    let scale = raster_scale(8000.0, 8000.0).expect("a bounded scale") as f32;
    let image_side = f64::from((8000.0 * scale).round());
    assert!(image_side < MAX_SIDE_PX && image_side * image_side <= MAX_PIXELS);
}

#[test]
fn a_typst_message_with_a_page_break_should_require_one_page() {
    assert!(matches!(render("First page #pagebreak() Second page", None), Err(RenderError::MultiplePages)));
}

#[test]
fn cached_typst_packages_should_resolve_nested_imports_and_assets() {
    let cache = tempfile::tempdir().expect("package cache");
    let package = |name, entry| {
        let path = cache.path().join("preview").join(name).join("1.0.0");
        std::fs::create_dir_all(&path).expect("package directory");
        std::fs::write(
            path.join("typst.toml"),
            format!("[package]\nname = {name:?}\nversion = \"1.0.0\"\nentrypoint = \"lib.typ\""),
        )
        .expect("package manifest");
        std::fs::write(path.join("lib.typ"), entry).expect("package entrypoint");
        path
    };
    package("test-wrapper", r#"#import "@preview/test-dep:1.0.0": label"#);
    let dependency = package("test-dep", r#"#let label = read("label.txt")"#);
    std::fs::write(dependency.join("label.txt"), "A dependency asset").expect("package asset");

    render(
        r#"#import "@preview/test-wrapper:1.0.0": label
#assert.eq(label, "A dependency asset")
#label"#,
        Some(cache.path()),
    )
    .expect("both packages compile from the cache");
}

#[test]
#[ignore = "downloads CeTZ and its dependencies from Typst Universe"]
fn a_typst_preview_should_render_a_cetz_drawing_from_typst_universe() {
    let cache = tempfile::tempdir().expect("package cache");
    let rendering = render(
        r#"#import "@preview/cetz:0.5.3": canvas, draw
#canvas({
  import draw: *
  circle((0, 0), radius: 0.6, fill: blue)
})"#,
        Some(cache.path()),
    )
    .expect("a CeTZ drawing and its dependencies");

    let png = image::load_from_memory_with_format(&rendering.png, image::ImageFormat::Png).expect("a PNG");
    assert!(png.to_rgb8().pixels().any(|pixel| pixel[2] > 170 && pixel[0] < 100));
}
