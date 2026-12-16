use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as _;

#[test]
#[ignore = "needs an X server on $DISPLAY"]
fn live_crtc_rects_match_the_monitors_randr_lists() {
    let (conn, screen) = x11rb::connect(None).expect("an X server");
    let root = conn.setup().roots[screen].root;
    conn.randr_query_version(1, 5).unwrap().reply().unwrap();
    let res = conn
        .randr_get_screen_resources_current(root)
        .unwrap()
        .reply()
        .unwrap();
    let mut seen = 0;
    for crtc in res.crtcs {
        let info = conn
            .randr_get_crtc_info(crtc, x11rb::CURRENT_TIME)
            .unwrap()
            .reply()
            .unwrap();
        let rect = super::x11_crtc_rect(crtc);
        if info.outputs.is_empty() || info.width == 0 {
            continue;
        }
        seen += 1;
        eprintln!("crtc {crtc}: {rect:?}, rotation {:?}", info.rotation);
        assert_eq!(
            rect,
            Some((
                info.x as i32,
                info.y as i32,
                info.width as u32,
                info.height as u32
            ))
        );
    }
    assert!(seen > 0, "positive control: some CRTC drives an output");
}
