//! Media files made byte by byte, so that a test can make them lie.
//!
//! Every video is PNG pictures (decoded by FFmpeg everywhere, each carrying
//! its own size) in an AVI or a Matroska file.

/// The pictures of a test video: each of one colour, shown for 40 ms.
#[derive(Clone)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Its colour, as RGB. Red unless a test tells pictures apart.
    pub color: [u8; 3],
    /// The size it says it has, if that is a lie.
    pub claims: Option<(u32, u32)>,
    /// Pixels per unit across and down, when they differ.
    pub density: Option<(u32, u32)>,
}

/// `count` pictures of one size.
pub fn pictures(count: usize, width: u32, height: u32) -> Vec<Picture> {
    vec![
        Picture {
            width,
            height,
            color: [255, 0, 0],
            claims: None,
            density: None,
        };
        count
    ]
}

impl Picture {
    fn png(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        if let Some((xppu, yppu)) = self.density {
            encoder.set_pixel_dims(Some(png::PixelDimensions {
                xppu,
                yppu,
                unit: png::Unit::Unspecified,
            }));
        }
        let pixels = self.color.repeat((self.width * self.height) as usize);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&pixels).unwrap();
        writer.finish().unwrap();
        if let Some((width, height)) = self.claims {
            // After the signature, the first chunk's length and its name.
            out[16..20].copy_from_slice(&width.to_be_bytes());
            out[20..24].copy_from_slice(&height.to_be_bytes());
            let crc = crc32(&out[12..29]).to_be_bytes();
            out[29..33].copy_from_slice(&crc);
        }
        out
    }
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg())
        })
    })
}

fn chunk(id: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    if !data.len().is_multiple_of(2) {
        out.push(0);
    }
    out
}

fn list(kind: &[u8; 4], children: &[Vec<u8>]) -> Vec<u8> {
    chunk(b"LIST", &[kind.to_vec(), children.concat()].concat())
}

fn le32(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

/// A BITMAPINFOHEADER, with no codec data after it.
fn bitmap_info(fourcc: [u8; 4], width: u32, height: u32) -> Vec<u8> {
    le32(&[
        40,
        width,
        height,
        1 | 24 << 16,
        u32::from_le_bytes(fourcc),
        0,
        0,
        0,
        0,
        0,
    ])
}

/// An AVI that declares its video to be `width` x `height`, whatever the size
/// of its pictures.
pub fn avi(width: u32, height: u32, pictures: &[Picture]) -> Vec<u8> {
    let pngs: Vec<_> = pictures.iter().map(Picture::png).collect();
    avi_of(width, height, &pngs)
}

/// [`avi`], of PNG files.
pub fn avi_of(width: u32, height: u32, pngs: &[Vec<u8>]) -> Vec<u8> {
    avi_of_codec(*b"MPNG", width, height, pngs)
}

/// An AVI that declares its video to be of the codec `fourcc`, whatever its
/// `packets` are.
pub fn avi_of_codec(fourcc: [u8; 4], width: u32, height: u32, packets: &[Vec<u8>]) -> Vec<u8> {
    let frames: Vec<_> = packets.iter().map(|png| chunk(b"00dc", png)).collect();
    let mut index = Vec::new();
    let mut offset = 4;
    for frame in &frames {
        index.extend(b"00dc");
        index.extend(le32(&[0x10, offset, frame.len() as u32 - 8]));
        offset += frame.len() as u32;
    }
    let count = frames.len() as u32;
    let header = le32(&[
        40_000, 0, 0, 0x10, count, 0, 1, 0, width, height, 0, 0, 0, 0,
    ]);
    let stream = [
        b"vids".to_vec(),
        fourcc.to_vec(),
        le32(&[0, 0, 0, 1, 25, 0, count, 0, 0, 0, 0, 0]),
    ]
    .concat();
    let headers = list(
        b"hdrl",
        &[
            chunk(b"avih", &header),
            list(
                b"strl",
                &[
                    chunk(b"strh", &stream),
                    chunk(b"strf", &bitmap_info(fourcc, width, height)),
                ],
            ),
        ],
    );
    let body = [
        b"AVI ".to_vec(),
        headers,
        list(b"movi", &frames),
        chunk(b"idx1", &index),
    ]
    .concat();
    chunk(b"RIFF", &body)
}

/// An AVI of `width` x `height` pictures, `per_color` of each of `colors` in
/// turn: a second of each with 25.
pub fn colored_avi(width: u32, height: u32, colors: &[[u8; 3]], per_color: usize) -> Vec<u8> {
    let pictures: Vec<_> = colors
        .iter()
        .flat_map(|&color| {
            let picture = Picture {
                color,
                ..pictures(1, width, height)[0]
            };
            std::iter::repeat_n(picture, per_color)
        })
        .collect();
    avi(width, height, &pictures)
}

/// An AVI of 10 pictures of 64 x 48.
pub fn small_avi() -> Vec<u8> {
    avi(64, 48, &pictures(10, 64, 48))
}

/// An EBML element with an eight-byte length.
fn element(id: u32, data: &[u8]) -> Vec<u8> {
    let id = id.to_be_bytes();
    let first = id.iter().position(|&b| b != 0).unwrap();
    let mut out = id[first..].to_vec();
    out.extend((1u64 << 56 | data.len() as u64).to_be_bytes());
    out.extend(data);
    out
}

fn number(id: u32, value: u64) -> Vec<u8> {
    element(id, &value.to_be_bytes())
}

/// A Matroska file of `count` pictures whose segment is `uid`. With `linked`,
/// it has an ordered chapter taken from the file whose segment that is.
pub fn mkv(uid: u8, count: usize, linked: Option<u8>) -> Vec<u8> {
    let (width, height) = (64, 48);
    let head = element(
        0x1A45DFA3,
        &[
            element(0x4282, b"matroska"),
            number(0x4287, 4),
            number(0x4285, 2),
        ]
        .concat(),
    );
    let info = element(
        0x1549A966,
        &[
            element(0x73A4, &[uid; 16]),
            number(0x2AD7B1, 1_000_000),
            element(0x4489, &(count as f64 * 40.0).to_be_bytes()),
        ]
        .concat(),
    );
    let tracks = element(
        0x1654AE6B,
        &element(
            0xAE,
            &[
                number(0xD7, 1),
                number(0x73C5, 1),
                number(0x83, 1),
                element(0x86, b"V_MS/VFW/FOURCC"),
                element(0x63A2, &bitmap_info(*b"MPNG", width, height)),
                element(
                    0xE0,
                    &[number(0xB0, width.into()), number(0xBA, height.into())].concat(),
                ),
            ]
            .concat(),
        ),
    );
    let chapters = linked.map(|other| {
        let chapter = |n: u64, start: u64, end: u64, segment: Option<u8>| {
            let segment = segment.map(|uid| element(0x6E67, &[uid; 16]));
            element(
                0xB6,
                &[
                    number(0x73C4, n),
                    number(0x91, start * 1_000_000),
                    number(0x92, end * 1_000_000),
                    segment.unwrap_or_default(),
                ]
                .concat(),
            )
        };
        element(
            0x1043A770,
            &element(
                0x45B9,
                &[
                    number(0x45DD, 1), // ordered
                    number(0x45DB, 1), // default
                    chapter(1, 0, 200, None),
                    chapter(2, 0, 200, Some(other)),
                ]
                .concat(),
            ),
        )
    });
    let blocks = pictures(count, width, height)
        .iter()
        .enumerate()
        .flat_map(|(i, picture)| {
            let time = (i as u16 * 40).to_be_bytes();
            element(
                0xA3,
                &[vec![0x81, time[0], time[1], 0x80], picture.png()].concat(),
            )
        })
        .collect::<Vec<_>>();
    let cluster = element(0x1F43B675, &[number(0xE7, 0), blocks].concat());
    let segment = element(
        0x18538067,
        &[info, tracks, chapters.unwrap_or_default(), cluster].concat(),
    );
    [head, segment].concat()
}

/// A tenth of a second of silence.
pub fn silent_wav() -> Vec<u8> {
    let format = [le32(&[1 | 1 << 16, 8000, 8000]), le32(&[1 | 8 << 16])].concat();
    let body = [
        b"WAVE".to_vec(),
        chunk(b"fmt ", &format),
        chunk(b"data", &[128; 800]),
    ]
    .concat();
    chunk(b"RIFF", &body)
}

/// A mono 8 kHz WAV whose sound is of the codec `tag` stands for, with the
/// codec's setup data `setup` after the format, and `data` as its sound.
pub fn wav_of_codec(tag: u16, setup: &[u8], data: &[u8]) -> Vec<u8> {
    let format = [
        le32(&[u32::from(tag) | 1 << 16, 8000, 1000, 1]),
        (setup.len() as u16).to_le_bytes().to_vec(),
        setup.to_vec(),
    ]
    .concat();
    let body = [
        b"WAVE".to_vec(),
        chunk(b"fmt ", &format),
        chunk(b"data", data),
    ]
    .concat();
    chunk(b"RIFF", &body)
}

/// A black PNG of any size, made without its pixels: one repeated deflate
/// match. Only the checksum at the end of them is left out.
pub fn blank_png(width: u32, height: u32) -> Vec<u8> {
    let mut bits = Bits::default();
    bits.push(0b011, 3); // the last block, with the fixed codes
    let literal_zero = 0b0000_1100; // 0x30, sent from its high bit
    bits.push(literal_zero, 8);
    let bytes = u64::from(height) * (1 + 3 * u64::from(width));
    for _ in 0..bytes / 258 {
        bits.push(0b1010_0011, 8); // length 258 (0xC5, from its high bit)
        bits.push(0, 5); // distance 1
    }
    for _ in 0..bytes % 258 {
        bits.push(literal_zero, 8);
    }
    bits.push(0, 7); // end of block
    let data = [vec![0x78, 0x01], bits.bytes].concat();
    let chunk = |name: &[u8], data: &[u8]| {
        let body = [name, data].concat();
        let length = (data.len() as u32).to_be_bytes().to_vec();
        [length, body.clone(), crc32(&body).to_be_bytes().to_vec()].concat()
    };
    let header = [
        &width.to_be_bytes()[..],
        &height.to_be_bytes(),
        &[8, 2, 0, 0, 0],
    ];
    [
        b"\x89PNG\r\n\x1a\n".to_vec(),
        chunk(b"IHDR", &header.concat()),
        chunk(b"IDAT", &data),
        chunk(b"IEND", b""),
    ]
    .concat()
}

/// Bits, the low one of each byte first.
#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    used: u32,
}

impl Bits {
    fn push(&mut self, value: u32, count: u32) {
        for i in 0..count {
            if self.used.is_multiple_of(8) {
                self.bytes.push(0);
            }
            let bit = (value >> i & 1) as u8;
            *self.bytes.last_mut().unwrap() |= bit << (self.used % 8);
            self.used += 1;
        }
    }
}

/// An MP4 box.
fn mp4_box(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let data = parts.concat();
    [&(8 + data.len() as u32).to_be_bytes()[..], kind, &data].concat()
}

/// An MP4 "full" box: a box whose data starts with a version and flags.
fn mp4_full(kind: &[u8; 4], version_flags: u32, parts: &[&[u8]]) -> Vec<u8> {
    let head = version_flags.to_be_bytes();
    mp4_box(kind, &[&[&head[..]], parts].concat())
}

fn be32(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_be_bytes()).collect()
}

/// An MP4 of about 600 bytes whose one video track says it has `samples`
/// samples of one size, in one chunk. FFmpeg builds an index entry for each
/// as it opens the file, before anything is decoded: 8 million samples took
/// it 335 MB (FFmpeg 8.0.1), and the samples' data is not there.
pub fn mp4_index_bomb(samples: u32) -> Vec<u8> {
    let (w, h) = (64u32, 64u32);
    let matrix = be32(&[0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000]);
    let mvhd = mp4_full(
        b"mvhd",
        0,
        &[
            &be32(&[0, 0, 1000, samples, 0x10000]),
            &[1, 0],
            &[0; 10],
            &matrix,
            &[0; 24],
            &be32(&[2]),
        ],
    );
    let tkhd = mp4_full(
        b"tkhd",
        3,
        &[
            &be32(&[0, 0, 1, 0, samples, 0, 0]),
            &[0; 8],
            &matrix,
            &be32(&[w << 16, h << 16]),
        ],
    );
    let mdhd = mp4_full(
        b"mdhd",
        0,
        &[&be32(&[0, 0, 25, samples]), &[0x55, 0xc4, 0, 0]],
    );
    let hdlr = mp4_full(b"hdlr", 0, &[&be32(&[0]), b"vide", &[0; 12], b"v\0"]);
    let vmhd = mp4_full(b"vmhd", 1, &[&[0; 8]]);
    let dinf = mp4_box(
        b"dinf",
        &[&mp4_full(
            b"dref",
            0,
            &[&be32(&[1]), &mp4_full(b"url ", 1, &[])],
        )],
    );
    // MPEG-4 Part 2, which an untrusted player decodes.
    let entry = mp4_box(
        b"mp4v",
        &[
            &[0; 6],
            &[0, 1],
            &[0; 16],
            &[(w >> 8) as u8, w as u8, (h >> 8) as u8, h as u8],
            &be32(&[0x48_0000, 0x48_0000, 0]),
            &[0, 1],
            &[0; 32],
            &[0, 24, 0xff, 0xff],
        ],
    );
    let stbl = mp4_box(
        b"stbl",
        &[
            &mp4_full(b"stsd", 0, &[&be32(&[1]), &entry]),
            &mp4_full(b"stts", 0, &[&be32(&[1, samples, 1])]),
            &mp4_full(b"stsc", 0, &[&be32(&[1, 1, samples, 1])]),
            // One size for every sample, so the count costs the file nothing.
            &mp4_full(b"stsz", 0, &[&be32(&[1, samples])]),
            &mp4_full(b"stco", 0, &[&be32(&[1, 0])]),
        ],
    );
    let minf = mp4_box(b"minf", &[&vmhd, &dinf, &stbl]);
    let mdia = mp4_box(b"mdia", &[&mdhd, &hdlr, &minf]);
    let trak = mp4_box(b"trak", &[&tkhd, &mdia]);
    let moov = mp4_box(b"moov", &[&mvhd, &trak]);
    let ftyp = mp4_box(b"ftyp", &[b"isom", &be32(&[0x200]), b"isomiso2mp41"]);
    [ftyp, moov, mp4_box(b"mdat", &[&[0; 16]])].concat()
}
