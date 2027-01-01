//! Whether a file is whole, by its own structure, before it is decoded. The decoders here are lenient on purpose
//! (a JPEG cut off half way still decodes, its missing rows filled in), which is right for a person's own file and
//! wrong for one that came over the network: there a short body is a failed transfer, not a picture. So:
//!
//! - PNG: every chunk lies inside the file with a correct CRC-32, and the file ends with `IEND`, nothing after it.
//! - JPEG: the segments from `SOI` follow one another with their lengths inside the file, the file ends with `EOI`,
//!   nothing after it, and every scan's Huffman codes are read through to its last block, every coefficient sent
//!   (the [`jpeg_scans`] module): ending a cut-off file with `EOI` does not make it whole.
//! - WebP: the RIFF length is the file's length less eight, and the chunks inside it fill it exactly.
//!
//! and then the whole file decodes.

mod jpeg_scans;

use crate::decode::sniff;
use crate::{Decoded, Error, Format};

/// `Ok` when `bytes` is a whole PNG, JPEG or WebP by the rules above and decodes; the reason otherwise.
pub fn check_complete(bytes: &[u8]) -> Result<(), Error> {
    decode_complete(bytes).map(|_| ())
}

/// Like [`decode`](fn@crate::decode), but first require a whole file by the structural checks above.
pub fn decode_complete(bytes: &[u8]) -> Result<Decoded, Error> {
    match sniff(bytes).ok_or(Error::Unrecognised)? {
        Format::Png => png(bytes),
        Format::Jpeg => jpeg_scans::check(bytes),
        Format::WebP => webp(bytes),
    }
    .map_err(|why| Error::Decode(why.into()))?;
    crate::decode(bytes)
}

fn u32_be(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn u32_le(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn png(bytes: &[u8]) -> Result<(), &'static str> {
    let mut at = 8;
    loop {
        let len = u32_be(bytes, at).ok_or("PNG cut off between chunks")? as usize;
        let end = at
            .checked_add(12)
            .and_then(|n| n.checked_add(len))
            .filter(|&e| e <= bytes.len())
            .ok_or("PNG chunk cut off")?;
        let crc = u32_be(bytes, end - 4).ok_or("PNG chunk cut off")?;
        if crc32fast::hash(&bytes[at + 4..end - 4]) != crc {
            return Err("PNG chunk CRC does not match");
        }
        if &bytes[at + 4..at + 8] == b"IEND" {
            return if end == bytes.len() {
                Ok(())
            } else {
                Err("bytes after IEND")
            };
        }
        at = end;
    }
}

fn webp(bytes: &[u8]) -> Result<(), &'static str> {
    let riff = u32_le(bytes, 4).ok_or("WebP cut off")? as usize;
    if riff.checked_add(8) != Some(bytes.len()) {
        return Err("WebP RIFF length is not the file's");
    }
    let mut at = 12;
    while at < bytes.len() {
        let size = u32_le(bytes, at + 4).ok_or("WebP chunk cut off")? as usize;
        let padded = size + (size & 1);
        at = at
            .checked_add(8)
            .and_then(|a| a.checked_add(padded))
            .filter(|&e| e <= bytes.len())
            .ok_or("WebP chunk cut off")?;
    }
    if at == 12 {
        return Err("WebP without chunks");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::*;

    fn testdata(name: &str) -> Vec<u8> {
        std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../testdata")
                .join(name),
        )
        .unwrap()
    }

    #[test]
    fn complete_decode_keeps_the_pixels_and_metadata() {
        for name in ["photo.jpg", "screenshot.png", "photo.webp"] {
            let bytes = testdata(name);
            let decoded = decode_complete(&bytes).unwrap();
            assert_eq!(decoded, crate::decode(&bytes).unwrap(), "{name}");
        }
    }

    #[test]
    fn whole_files_pass() {
        for name in [
            "photo.jpg",
            "screenshot.png",
            "icon.png",
            "gradient.png",
            "photo.webp",
        ] {
            assert_eq!(check_complete(&testdata(name)), Ok(()), "{name}");
        }
        assert_eq!(check_complete(&png_of(&gradient(20, 10, true))), Ok(()));
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 80)
            .encode(&[9u8; 16 * 16 * 3], 16, 16, image::ExtendedColorType::Rgb8)
            .unwrap();
        assert_eq!(check_complete(&jpeg), Ok(()));
        // Sizes that leave partial MCUs, colour and grey, from this crate's own encoder.
        for (w, h) in [(1, 1), (17, 9), (33, 47), (250, 3)] {
            let img = gradient(w, h, false);
            for grey in [false, true] {
                let mut out = Vec::new();
                let rgb: Vec<u8> = img
                    .rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|p| if grey { vec![p[1]] } else { p[..3].to_vec() })
                    .collect();
                let colour = if grey {
                    image::ExtendedColorType::L8
                } else {
                    image::ExtendedColorType::Rgb8
                };
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 75)
                    .encode(&rgb, w, h, colour)
                    .unwrap();
                assert_eq!(check_complete(&out), Ok(()), "{w}×{h} grey {grey}");
            }
        }
    }

    /// The first `n` bytes of a JPEG with an `EOI` put after them, as a server that lost the rest might send it.
    fn closed(jpeg: &[u8], n: usize) -> Vec<u8> {
        let mut cut = jpeg[..n].to_vec();
        cut.extend_from_slice(&[0xFF, 0xD9]);
        cut
    }

    /// Regression: the first 310,000 bytes of photo.jpg with `FF D9` after them passed, and decoded to a picture
    /// whose lowest 400 rows were grey.
    #[test]
    fn a_cut_off_jpeg_closed_with_an_eoi_is_not_whole() {
        let photo = testdata("photo.jpg");
        let cut = closed(&photo, 310_000);
        assert!(crate::decode(&cut).is_ok(), "the lenient decoder takes it");
        assert_eq!(
            check_complete(&cut),
            Err(Error::Decode(
                "JPEG scan data runs short of its blocks".into()
            ))
        );
        for n in [
            700,
            2_000,
            100_000,
            500_000,
            photo.len() - 3,
            photo.len() - 4,
            photo.len() - 10,
        ] {
            assert!(check_complete(&closed(&photo, n)).is_err(), "cut at {n}");
        }
    }

    /// A progressive file (4:2:0, restart markers, DC and AC refinement scans; `testdata/generate.py`) is whole, and
    /// cut anywhere, in a scan or between two, then closed with an `EOI`, it is not.
    #[test]
    fn a_progressive_jpeg_is_read_through_every_scan() {
        let jpeg = testdata("progressive.jpg");
        assert_eq!(check_complete(&jpeg), Ok(()));
        let scans: Vec<usize> = jpeg
            .windows(2)
            .enumerate()
            .filter(|(_, w)| w == &[0xFF, 0xDA])
            .map(|(i, _)| i)
            .collect();
        assert_eq!(scans.len(), 10, "Pillow's progression");
        for &at in &scans {
            assert!(
                check_complete(&closed(&jpeg, at)).is_err(),
                "cut just before the scan at {at}"
            );
        }
        for n in (300..jpeg.len() - 2).step_by(997) {
            assert!(check_complete(&closed(&jpeg, n)).is_err(), "cut at {n}");
        }
        assert!(
            crate::decode(&closed(&jpeg, jpeg.len() / 2)).is_ok(),
            "the lenient decoder takes half of it"
        );
    }

    /// Codes that are not in the scan's table, or that run past the end of a block, are an error in the data,
    /// though the file's segments and its length are as they should be.
    #[test]
    fn damaged_jpeg_scan_data_is_not_whole() {
        for name in ["photo.jpg", "progressive.jpg"] {
            let jpeg = testdata(name);
            let sos = jpeg.windows(2).position(|w| w == [0xFF, 0xDA]).unwrap();
            let data = sos + 2 + usize::from(u16::from_be_bytes([jpeg[sos + 2], jpeg[sos + 3]]));
            // Ones throughout a stretch: an all-ones code is never assigned (T.81 C), so a table runs out.
            let mut ones = jpeg.clone();
            for b in &mut ones[data + 40..data + 400] {
                *b = if *b == 0xFF { 0xFF } else { 0xFE };
            }
            assert!(check_complete(&ones).is_err(), "{name}: ones");
            // Bytes taken out of a scan's middle, the rest whole: the scan runs short or out of step.
            let mut shorter = jpeg.clone();
            shorter.drain(data + 100..data + 160);
            assert!(check_complete(&shorter).is_err(), "{name}: bytes taken out");
        }
    }

    /// Regression: the first 310,000 of photo.jpg's 647,603 bytes decoded, and were taken as Tinify's result.
    #[test]
    fn a_cut_off_jpeg_is_not_whole_though_it_decodes() {
        let photo = testdata("photo.jpg");
        let cut = &photo[..310_000];
        assert!(
            crate::decode(cut).is_ok(),
            "the lenient decoder takes it, which is why this check exists"
        );
        assert!(check_complete(cut).is_err());
        assert!(check_complete(&photo[..photo.len() - 2]).is_err(), "no EOI");
        assert!(
            check_complete(&photo[..photo.len() - 1]).is_err(),
            "half an EOI"
        );
        let mut trailing = photo.clone();
        trailing.extend_from_slice(b"junk");
        assert!(check_complete(&trailing).is_err());
        assert!(
            check_complete(&photo[..1000]).is_err(),
            "cut inside the headers"
        );
    }

    /// Regression: deleting the byte at offset 33,500 of progressive.jpg, or putting `FF D6` before photo.jpg's
    /// `EOI`, still passed. F.1.2.3: a segment ends with its last byte padded with 1-bits, then its marker, nothing
    /// between; and no restart marker follows a scan's last interval.
    #[test]
    fn a_segment_ends_on_its_padding_and_its_marker() {
        let progressive = testdata("progressive.jpg");
        let mut short = progressive.clone();
        short.remove(33_500);
        assert!(check_complete(&short).is_err());
        let photo = testdata("photo.jpg");
        let before_eoi = |insert: &[u8]| {
            let mut v = photo[..photo.len() - 2].to_vec();
            v.extend_from_slice(insert);
            v.extend_from_slice(&[0xFF, 0xD9]);
            v
        };
        assert_eq!(
            jpeg_scans::check(&before_eoi(&[0xFF, 0xD6])),
            Err("a JPEG restart marker after the scan's last interval")
        );
        assert_eq!(
            jpeg_scans::check(&before_eoi(&[0x12])),
            Err("JPEG scan data has bytes left before a marker")
        );
        assert_eq!(
            jpeg_scans::check(&before_eoi(&[0xFF, 0xFF])),
            Ok(()),
            "fill bytes before a marker are allowed (B.1.1.2)"
        );
        // Regression: `FF D6` between two segments, after a DRI and before the second scan's SOS, was skipped.
        let mut between = progressive.clone();
        assert_eq!(&between[2120..2122], &[0xFF, 0xDA], "the second scan's SOS");
        between.splice(2120..2120, [0xFF, 0xD6]);
        assert_eq!(
            jpeg_scans::check(&between),
            Err("a JPEG restart marker outside a scan")
        );
        assert!(check_complete(&between).is_err());
        let mut after_soi = photo.clone();
        after_soi.splice(2..2, [0xFF, 0xD0]);
        assert_eq!(
            jpeg_scans::check(&after_soi),
            Err("a JPEG restart marker outside a scan")
        );
        // Not every byte taken out is found: Huffman codes fall back into step, and when the interval then still
        // decodes to its blocks and ends on its padding the file is well formed with wrong content (about half of the
        // single bytes taken out of this file are like that). Such a file is not what a cut-off transfer leaves.
        // Small files, each a rule: the padding, bytes before the marker, a restart marker past the last interval.
        let dc = |data: &[u8]| {
            progressive_grey(None, &[(&[0, 0, 0x00], data), (&[1, 63, 0x00], &[0x1F])])
        };
        assert_eq!(jpeg_scans::check(&dc(&[0x0F])), Ok(()));
        assert_eq!(
            jpeg_scans::check(&dc(&[0x00])),
            Err("JPEG scan data padded with other than 1-bits")
        );
        assert_eq!(
            jpeg_scans::check(&dc(&[0x0F, 0x12])),
            Err("JPEG scan data has bytes left before a marker")
        );
        assert_eq!(
            jpeg_scans::check(&dc(&[0x0F, 0xFF, 0xD0])),
            Err("a JPEG restart marker after the scan's last interval")
        );
        assert_eq!(jpeg_scans::check(&dc(&[0x0F, 0xFF, 0xFF])), Ok(()));
    }

    /// A progressive JPEG of one 8-bit grey component two blocks wide, its DC table giving category 0 to the code
    /// `00` and its AC table EOB1 to `00` and EOB0 to `01`, with a restart interval if `restart`, and `scans` as
    /// (Ss, Se, Ah/Al) and their data.
    fn progressive_grey(restart: Option<u16>, scans: &[(&[u8; 3], &[u8])]) -> Vec<u8> {
        grey(0xC2, 2, restart, &[0x00], &[0x10, 0x00], scans)
    }

    /// A JPEG of one 8-bit grey component `blocks` blocks wide and one high, by frame marker `sof`, its tables
    /// giving `dc` and `ac` the two-bit codes `00`, `01`, `10` in order.
    fn grey(
        sof: u8,
        blocks: u16,
        restart: Option<u16>,
        dc: &[u8],
        ac: &[u8],
        scans: &[(&[u8; 3], &[u8])],
    ) -> Vec<u8> {
        let segment = |out: &mut Vec<u8>, marker: u8, body: &[u8]| {
            out.extend_from_slice(&[0xFF, marker]);
            out.extend_from_slice(&(body.len() as u16 + 2).to_be_bytes());
            out.extend_from_slice(body);
        };
        let table = |class_id: u8, values: &[u8]| {
            let mut t = vec![class_id, 0, values.len() as u8];
            t.extend_from_slice(&[0; 14]);
            t.extend_from_slice(values);
            t
        };
        let mut out = vec![0xFF, 0xD8];
        let w = (blocks * 8).to_be_bytes();
        segment(&mut out, sof, &[8, 0, 8, w[0], w[1], 1, 1, 0x11, 0]);
        segment(&mut out, 0xC4, &table(0x00, dc));
        segment(&mut out, 0xC4, &table(0x10, ac));
        if let Some(r) = restart {
            segment(&mut out, 0xDD, &r.to_be_bytes());
        }
        for (spectral, data) in scans {
            segment(
                &mut out,
                0xDA,
                &[1, 1, 0x00, spectral[0], spectral[1], spectral[2]],
            );
            out.extend_from_slice(data);
        }
        out.extend_from_slice(&[0xFF, 0xD9]);
        out
    }

    /// G.1.1.1: a component's first DC scan comes before its AC scans. G.1.2.2: an end-of-band run stays inside its
    /// restart interval and its scan, and says no more blocks than are left.
    #[test]
    fn scans_keep_their_order_and_end_of_band_runs_their_bounds() {
        let (dc, ac) = (&[0, 0, 0x00], &[1, 63, 0x00]);
        assert_eq!(
            jpeg_scans::check(&progressive_grey(None, &[(dc, &[0x0F]), (ac, &[0x1F])])),
            Ok(()),
            "EOB1 + 0: a run of both blocks"
        );
        assert_eq!(
            jpeg_scans::check(&progressive_grey(None, &[(ac, &[0x1F]), (dc, &[0x0F])])),
            Err("JPEG AC scan before the component's first DC scan")
        );
        assert_eq!(
            jpeg_scans::check(&progressive_grey(None, &[(dc, &[0x0F]), (ac, &[0x3F])])),
            Err("JPEG end-of-band run past its restart interval or scan"),
            "EOB1 + 1: three blocks, two left"
        );
        // An interval of one block: each block's band ends on its own, EOB0, before the restart marker.
        let rst = |first: u8, second: u8| [first, 0xFF, 0xD0, second];
        assert_eq!(
            jpeg_scans::check(&progressive_grey(
                Some(1),
                &[(dc, &rst(0x3F, 0x3F)), (ac, &rst(0x7F, 0x7F))]
            )),
            Ok(())
        );
        assert_eq!(
            jpeg_scans::check(&progressive_grey(
                Some(1),
                &[(dc, &rst(0x3F, 0x3F)), (ac, &rst(0x1F, 0x7F))]
            )),
            Err("JPEG end-of-band run past its restart interval or scan"),
            "a run of two blocks across the restart marker"
        );
        assert_eq!(
            jpeg_scans::check(&progressive_grey(
                Some(1),
                &[(dc, &[0x3F, 0xFF, 0xD1, 0x3F]), (ac, &rst(0x7F, 0x7F))]
            )),
            Err("JPEG restart marker missing or out of order")
        );
    }

    /// F.1.2.1 and F.1.2.2 (Tables F.1 and F.2): with 8-bit samples a DC difference category is at most 11 and an
    /// AC coefficient's size at most 10; F.1.2.2.1: in a sequential scan the only symbols of size 0 are EOB (0x00)
    /// and ZRL (0xF0).
    #[test]
    fn categories_stay_within_8_bit_limits() {
        const BAD: Result<(), &str> = Err("JPEG scan data holds a code its table lacks");
        let all = &[0, 63, 0x00];
        let baseline = |dc: &[u8], ac: &[u8], data: &[u8]| {
            jpeg_scans::check(&grey(0xC0, 1, None, dc, ac, &[(all, data)]))
        };
        assert_eq!(
            baseline(&[0], &[0x00], &[0x0F]),
            Ok(()),
            "category 0, then EOB"
        );
        // DC `00`, AC `00` (size 10) and its ten bits, then EOB `01`: sixteen bits, no padding.
        assert_eq!(
            baseline(&[0], &[0x0A, 0x00], &[0x00, 0x01]),
            Ok(()),
            "size 10 is the largest"
        );
        assert_eq!(baseline(&[12], &[0x00], &[0x0F]), BAD, "DC category 12");
        assert_eq!(baseline(&[0], &[0x0B], &[0x0F]), BAD, "AC size 11");
        for rs in [0x10, 0x20, 0xE0] {
            assert_eq!(
                baseline(&[0], &[rs], &[0x0F]),
                BAD,
                "RS {rs:#04x} in a sequential scan"
            );
        }
        let (dc, ac) = (&[0, 0, 0x00], &[1, 63, 0x00]);
        assert_eq!(
            jpeg_scans::check(&grey(
                0xC2,
                2,
                None,
                &[12],
                &[0x00],
                &[(dc, &[0x0F]), (ac, &[0x5F])]
            )),
            BAD,
            "progressive DC category 12"
        );
        assert_eq!(
            jpeg_scans::check(&grey(
                0xC2,
                2,
                None,
                &[0],
                &[0x0B],
                &[(dc, &[0x0F]), (ac, &[0x0F])]
            )),
            BAD,
            "progressive AC size 11"
        );
        // EOBn with n above 0 is a progressive symbol (Table G.1): fine there, as in the tests above.
    }

    #[test]
    fn a_cut_off_or_damaged_png_is_not_whole() {
        let png = testdata("screenshot.png");
        assert!(check_complete(&png[..png.len() - 12]).is_err(), "no IEND");
        assert!(check_complete(&png[..png.len() / 2]).is_err());
        let mut damaged = png.clone();
        let idat = damaged.windows(4).position(|w| w == b"IDAT").unwrap();
        damaged[idat + 20] ^= 1;
        assert_eq!(
            check_complete(&damaged),
            Err(Error::Decode("PNG chunk CRC does not match".into()))
        );
        let mut trailing = png.clone();
        trailing.push(0);
        assert!(check_complete(&trailing).is_err());
    }

    #[test]
    fn png_checks_the_crc_of_ancillary_chunks_and_empty_iend() {
        use crate::decode::fixtures::{png_chunk, with_chunks_after_ihdr};

        let image = png_of(&gradient(2, 2, false));
        let text = png_chunk(b"tEXt", b"Title\0example");
        let mut bytes = with_chunks_after_ihdr(&image, &[text]);
        assert_eq!(check_complete(&bytes), Ok(()));

        let kind = bytes.windows(4).position(|w| w == b"tEXt").unwrap();
        // A change to the chunk type, its data, or the CRC of the empty IEND.
        for at in [kind, kind + 4, bytes.len() - 1] {
            bytes[at] ^= 1;
            assert_eq!(
                check_complete(&bytes),
                Err(Error::Decode("PNG chunk CRC does not match".into()))
            );
            bytes[at] ^= 1;
        }
    }

    #[test]
    fn a_webp_whose_riff_length_disagrees_is_not_whole() {
        let webp = testdata("photo.webp");
        assert!(check_complete(&webp[..webp.len() - 100]).is_err());
        let mut longer = webp.clone();
        longer.extend_from_slice(&[0, 0]);
        assert!(
            check_complete(&longer).is_err(),
            "bytes past the RIFF length"
        );
        let mut lying = webp.clone();
        let riff = u32::from_le_bytes(lying[4..8].try_into().unwrap()) + 2;
        lying[4..8].copy_from_slice(&riff.to_le_bytes());
        lying.extend_from_slice(&[0, 0]);
        assert!(
            check_complete(&lying).is_err(),
            "a RIFF length that covers bytes no chunk accounts for"
        );
        assert_eq!(check_complete(b"hello"), Err(Error::Unrecognised));
    }
}
