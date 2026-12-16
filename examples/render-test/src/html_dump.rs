//! The `--dump-html` mode: each fixture's laid-out DOM serialized to HTML.

use std::path::Path;

use crate::cases::TestCase;

/// Mount each test component, run layout, then serialize its DOM tree to HTML.
pub(crate) fn dump_html_baselines(tests: &[TestCase], filter: &[&str], output_dir: &Path) {
    use rinch::app::RinchApp;
    use rinch_dom::html_serializer::serialize_to_html;

    // Get the full CSS (theme + components)
    let css = rinch_core::get_current_theme_css().unwrap_or_default();

    let html_dir = output_dir.join("html");
    std::fs::create_dir_all(&html_dir).expect("create html output dir");

    let tests_to_run: Vec<&TestCase> = if filter.is_empty() {
        tests.iter().collect()
    } else {
        tests
            .iter()
            .filter(|t| filter.iter().any(|f| t.name.contains(f)))
            .collect()
    };

    println!(
        "Dumping {} HTML baseline(s) to {}",
        tests_to_run.len(),
        html_dir.display()
    );

    for test in &tests_to_run {
        let mut app = RinchApp::new(test.component);
        app.mount_component(test.width as f32, test.height as f32);

        let doc = app.doc().expect("document should be mounted");
        let doc = doc.borrow();
        let html = serialize_to_html(&doc.tree, &css, test.width, test.height);

        let path = html_dir.join(format!("{}.html", test.name));
        std::fs::write(&path, &html).expect("write HTML");
        println!(
            "  {} ({}x{}) -> {}",
            test.name,
            test.width,
            test.height,
            path.display()
        );
    }

    println!("Done!");
}
