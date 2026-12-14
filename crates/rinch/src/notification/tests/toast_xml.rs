//! The Windows toast XML (platform-neutral).

use super::request;

#[test]
fn toast_xml_escapes_text_and_names_the_image() {
    use super::backend::toast_xml::toast_xml;
    let xml = toast_xml(&request(
        "Tom & <Jerry>",
        "\"quoted\" it's\u{1}",
        Some(r"C:\Temp\rinch-notifications\a b.png"),
    ));
    assert_eq!(
        xml,
        "<toast launch=\"rinch-body\"><visual><binding template=\"ToastGeneric\">\
         <text>Tom &amp; &lt;Jerry&gt;</text>\
         <text>&quot;quoted&quot; it&apos;s</text>\
         <image placement=\"appLogoOverride\" src=\"file:///C:/Temp/rinch-notifications/a b.png\"/>\
         </binding></visual></toast>"
    );
    assert_eq!(
        toast_xml(&request("t", "", None)),
        "<toast launch=\"rinch-body\"><visual><binding template=\"ToastGeneric\"><text>t</text></binding></visual></toast>",
        "no body, no second line"
    );
}
