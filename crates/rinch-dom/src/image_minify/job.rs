//! Making a mipmap level across frames (#2747): an image larger than a whole
//! frame's work budget is reduced a band of rows at a time.

use super::filter::{finish, halve, halvings, premultiply_rgba};
use super::*;

/// Make as much of the `dw` x `dh` copy of `image` (keyed `key`) as this
/// frame's budget left affords, at least one row of a level on a frame that
/// has made nothing else, so it always progresses (#2747). The copy when it is
/// done, byte for byte [`mip_downscale`]'s; `None` while rows remain.
pub(super) fn advance_job(
    key: (u64, u32, u32),
    image: &DecodedImage,
    dw: u32,
    dh: u32,
    budget: u64,
) -> Option<Vec<u8>> {
    CACHE.with_borrow_mut(|c| {
        let frame = c.frame;
        let mut left = budget.saturating_sub(c.work);
        let mut force = c.work == 0;
        let job = c.jobs.entry(key).or_insert_with(|| Job {
            level: None,
            w: image.width as usize,
            h: image.height as usize,
            halvings_left: halvings(image.width, image.height, dw, dh),
            next: Vec::new(),
            next_rows: 0,
            opaque: true,
            scanned: false,
            last_frame: frame,
        });
        job.last_frame = frame;
        let mut spent = 0u64;
        // A pass is owed while a halving is, or while the level is still
        // the straight source not yet scanned (premultiplied in a pass of its
        // own when no halving does it; kept only once a row is translucent).
        loop {
            let halving = job.halvings_left > 0 && !(job.w == 1 && job.h == 1);
            let premultiply = !halving && job.level.is_none() && !job.scanned;
            if !halving && !premultiply {
                break;
            }
            let (w, h) = (job.w, job.h);
            let (nw, nh) = if halving {
                ((w / 2).max(1), (h / 2).max(1))
            } else {
                (w, h)
            };
            // Source rows read per row made.
            let per_row = if !halving || h == 1 { 1 } else { 2 };
            let cost = (per_row * w) as u64;
            let mut rows = ((left / cost) as usize).min(nh - job.next_rows);
            if rows == 0 && force {
                rows = 1;
            }
            if rows == 0 {
                break;
            }
            force = false;
            let spend = rows as u64 * cost;
            left = left.saturating_sub(spend);
            spent += spend;
            // The band of the level above those rows read: 2 per row, and
            // the third of a 1-2-1 filter across an odd side.
            let a = job.next_rows;
            let (y0, y1) = if !halving {
                (a, a + rows)
            } else if h == 1 {
                (0, 1)
            } else {
                (2 * a, (2 * (a + rows) + h % 2).min(h))
            };
            let above: &[u8] = job.level.as_deref().unwrap_or(&image.data);
            let band = &above[y0 * w * 4..y1 * w * 4];
            // The source is straight alpha: premultiply what is not opaque.
            let was_opaque = job.opaque;
            let premultiplied;
            let band =
                if job.level.is_none() && !band.as_chunks::<4>().0.iter().all(|p| p[3] == 255) {
                    job.opaque = false;
                    premultiplied = premultiply_rgba(band);
                    &premultiplied[..]
                } else {
                    band
                };
            if halving {
                let made = halve(band, w, y1 - y0);
                job.next.extend_from_slice(&made);
            } else if !job.opaque {
                // The first translucent band: the opaque rows scanned before
                // it are their own premultiplied form, kept as they are.
                if was_opaque {
                    job.next.extend_from_slice(&image.data[..y0 * w * 4]);
                }
                job.next.extend_from_slice(band);
            }
            job.next_rows += rows;
            if job.next_rows == nh {
                if !halving && job.opaque {
                    job.scanned = true;
                } else {
                    job.level = Some(std::mem::take(&mut job.next));
                }
                (job.w, job.h) = (nw, nh);
                job.next_rows = 0;
                if halving {
                    job.halvings_left -= 1;
                }
            }
        }
        c.work += spent;
        let job = c.jobs.get(&key)?;
        if job.halvings_left > 0 && !(job.w == 1 && job.h == 1)
            || job.level.is_none() && !job.scanned
        {
            return None;
        }
        let job = c.jobs.remove(&key)?;
        let (w, h) = (job.w, job.h);
        let level = match job.level {
            Some(level) => std::borrow::Cow::Owned(level),
            None => std::borrow::Cow::Borrowed(&image.data[..]),
        };
        c.work += u64::from(dw) * u64::from(dh);
        Some(finish(level, w, h, dw, dh, job.opaque))
    })
}
