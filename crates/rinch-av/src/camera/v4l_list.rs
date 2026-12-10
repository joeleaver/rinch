//! Cameras on Linux (#3272): the V4L2 nodes that capture video, named as
//! their product is, in node order with the first the default. This is
//! what a browser lists: Chrome and Firefox keep only nodes whose
//! `VIDIOC_QUERYCAP` device capabilities include video capture.
//!
//! - A UVC camera exposes two nodes, `/dev/videoN` (capture) and
//!   `/dev/videoN+1` (metadata, `V4L2_CAP_META_CAPTURE` only). The second
//!   cannot give pictures, and listing it showed one camera twice.
//! - V4L2's `card` (sysfs `name`) is cut to 31 bytes, so a UVC camera
//!   reads `"Brand Model: Brand M"`. A USB device's own `product` string
//!   (sysfs, beside the interface the node belongs to) is whole.
//!
//! Listing opens each node only for `VIDIOC_QUERYCAP`, which starts no
//! capture. The decision is [`cameras`], a pure function of what was read,
//! tested on fixtures; [`nodes`] reads a sysfs tree, tested on a fixture
//! tree.

use std::path::Path;

use crate::device::{DeviceId, DeviceInfo, DeviceKind};

/// `V4L2_CAP_VIDEO_CAPTURE`.
const CAP_VIDEO_CAPTURE: u32 = 0x0000_0001;
/// `V4L2_CAP_VIDEO_CAPTURE_MPLANE`.
const CAP_VIDEO_CAPTURE_MPLANE: u32 = 0x0000_1000;

/// What the listing read about one `/dev/videoN` node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Node {
    /// `N`: nokhwa opens `/dev/videoN` for `CameraIndex::Index(N)`.
    pub index: u32,
    /// The driver's name (sysfs `name`: V4L2's `card`, at most 31 bytes).
    pub card: String,
    /// The USB product string of the device the node belongs to.
    pub product: Option<String>,
    /// `VIDIOC_QUERYCAP`'s `device_caps`; `None` when the node could not
    /// be opened (no permission, or gone), so it cannot be used either.
    pub device_caps: Option<u32>,
}

/// The cameras among `nodes`: those that capture video, by node number,
/// the first flagged default (what [`super::open_camera`] opens).
pub(crate) fn cameras(mut nodes: Vec<Node>) -> Vec<DeviceInfo> {
    nodes.retain(|n| {
        n.device_caps
            .is_some_and(|c| c & (CAP_VIDEO_CAPTURE | CAP_VIDEO_CAPTURE_MPLANE) != 0)
    });
    nodes.sort_by_key(|n| n.index);
    nodes
        .into_iter()
        .enumerate()
        .map(|(i, n)| DeviceInfo {
            id: DeviceId(n.index.to_string()),
            name: n.product.unwrap_or(n.card),
            kind: DeviceKind::Camera,
            is_default: i == 0,
        })
        .collect()
}

/// The `videoN` nodes under `sys` (`/sys/class/video4linux`), with their
/// capabilities from `caps(N)`.
pub(crate) fn nodes(sys: &Path, caps: impl Fn(u32) -> Option<u32>) -> Vec<Node> {
    let Ok(dir) = std::fs::read_dir(sys) else {
        return Vec::new();
    };
    dir.filter_map(|e| {
        let e = e.ok()?;
        let index: u32 = e
            .file_name()
            .to_str()?
            .strip_prefix("video")?
            .parse()
            .ok()?;
        let path = e.path();
        let card = read_trimmed(&path.join("name")).unwrap_or_else(|| format!("video{index}"));
        Some(Node {
            index,
            card,
            product: usb_product(&path),
            device_caps: caps(index),
        })
    })
    .collect()
}

/// The USB `product` of the device a node belongs to: its `device` link
/// leads to the USB interface (`1-2:1.0`), whose parent is the device.
/// `None` for a node that is not on USB (a platform camera, a loopback).
fn usb_product(node: &Path) -> Option<String> {
    let interface = std::fs::canonicalize(node.join("device")).ok()?;
    read_trimmed(&interface.parent()?.join("product"))
}

fn read_trimmed(path: &Path) -> Option<String> {
    let s = std::fs::read_to_string(path).ok()?;
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_owned())
}

/// `VIDIOC_QUERYCAP` on `/dev/videoN`: its device capabilities.
pub(crate) fn query_device_caps(index: u32) -> Option<u32> {
    let dev = v4l::Device::new(index as usize).ok()?;
    dev.query_caps().ok().map(|c| c.capabilities.bits())
}

/// The cameras of this system.
pub(crate) fn list() -> Vec<DeviceInfo> {
    cameras(nodes(
        Path::new("/sys/class/video4linux"),
        query_device_caps,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `device_caps` of a UVC camera's two nodes, as the kernel reports them.
    const UVC_CAPTURE: u32 = 0x0420_0001; // VIDEO_CAPTURE | STREAMING | EXT_PIX_FORMAT
    const UVC_META: u32 = 0x0480_0000; // META_CAPTURE | STREAMING

    fn node(index: u32, card: &str, product: Option<&str>, caps: Option<u32>) -> Node {
        Node {
            index,
            card: card.into(),
            product: product.map(Into::into),
            device_caps: caps,
        }
    }

    #[test]
    fn metadata_nodes_are_not_cameras() {
        let list = cameras(vec![
            node(1, "Cam A: Cam A", None, Some(UVC_META)),
            node(0, "Cam A: Cam A", None, Some(UVC_CAPTURE)),
            node(3, "Cam B", None, Some(UVC_META)),
            node(2, "Cam B", None, Some(UVC_CAPTURE)),
            // Multi-planar capture (a phone-class ISP) is a camera too.
            node(4, "isp", None, Some(CAP_VIDEO_CAPTURE_MPLANE)),
            // A node that could not be opened is not offered.
            node(5, "locked", None, None),
        ]);
        let ids: Vec<&str> = list.iter().map(|d| d.id.0.as_str()).collect();
        assert_eq!(ids, ["0", "2", "4"]);
        let defaults: Vec<bool> = list.iter().map(|d| d.is_default).collect();
        assert_eq!(defaults, [true, false, false]);
    }

    #[test]
    fn the_usb_product_names_the_camera() {
        let list = cameras(vec![
            node(
                0,
                "Acme Studio: Acme Studio Pro",
                Some("Acme Studio Pro 4K Webcam"),
                Some(UVC_CAPTURE),
            ),
            node(2, "platform cam", None, Some(UVC_CAPTURE)),
        ]);
        assert_eq!(list[0].name, "Acme Studio Pro 4K Webcam");
        assert_eq!(list[1].name, "platform cam");
    }

    #[test]
    fn nodes_read_a_sysfs_tree() {
        let root = std::env::temp_dir().join(format!("rinch-av-v4l-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let usb = root.join("devices/usb1/1-2");
        let iface = usb.join("1-2:1.0");
        std::fs::create_dir_all(&iface).unwrap();
        std::fs::write(usb.join("product"), "Full Product Name Camera\n").unwrap();
        let class = root.join("class");
        for (n, name) in [
            (0, "Full Product: Full Produc"),
            (1, "Full Product: Full Produc"),
        ] {
            let d = class.join(format!("video{n}"));
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("name"), format!("{name}\n")).unwrap();
            std::os::unix::fs::symlink(&iface, d.join("device")).unwrap();
        }
        // Not on USB: no `device` link.
        let d = class.join("video7");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("name"), "loopback\n").unwrap();
        // Not a node.
        std::fs::create_dir_all(class.join("v4l-subdev0")).unwrap();

        let caps = |n: u32| match n {
            0 | 7 => Some(UVC_CAPTURE),
            1 => Some(UVC_META),
            _ => None,
        };
        let mut nodes = nodes(&class, caps);
        nodes.sort_by_key(|n| n.index);
        assert_eq!(
            nodes,
            [
                node(
                    0,
                    "Full Product: Full Produc",
                    Some("Full Product Name Camera"),
                    Some(UVC_CAPTURE)
                ),
                node(
                    1,
                    "Full Product: Full Produc",
                    Some("Full Product Name Camera"),
                    Some(UVC_META)
                ),
                node(7, "loopback", None, Some(UVC_CAPTURE)),
            ]
        );
        let list = cameras(nodes);
        let got: Vec<(&str, &str, bool)> = list
            .iter()
            .map(|d| (d.id.0.as_str(), d.name.as_str(), d.is_default))
            .collect();
        assert_eq!(
            got,
            [
                ("0", "Full Product Name Camera", true),
                ("7", "loopback", false)
            ]
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}
