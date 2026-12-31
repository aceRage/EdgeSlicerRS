use super::*;

/// Of an H.264 stream of 1920 x 1080 (High, x264) and of go2rtc's sample in
/// the apps' own tests (Baseline, 128 x 72).
pub(crate) const SPS: &str = "67640028acb403c0113f2e0220000003002000000781e30654";
pub(crate) const PPS: &str = "68ef3cb0";
const SMALL: &str = "6742c00ada082fe5c0440000030004000003007a3c489a80";

pub(crate) fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len() / 2)
        .map(|at| u8::from_str_radix(&hex[at * 2..at * 2 + 2], 16).unwrap())
        .collect()
}

/// The boxes of `data`, with those in them, as "moov/trak/mdia", and what
/// each holds.
pub(crate) fn boxes(data: &[u8], within: &str) -> Vec<(String, Vec<u8>)> {
    let (mut out, mut at) = (Vec::new(), 0);
    while at < data.len() {
        let size = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
        assert!(
            size >= 8 && at + size <= data.len(),
            "a box of {size} at {at}"
        );
        let name = std::str::from_utf8(&data[at + 4..at + 8]).unwrap();
        let path = format!("{within}{name}");
        let inside = &data[at + 8..at + size];
        out.push((path.clone(), inside.to_vec()));
        if matches!(
            name,
            "moov" | "trak" | "mdia" | "minf" | "dinf" | "stbl" | "mvex" | "moof" | "traf"
        ) {
            out.extend(boxes(inside, &format!("{path}/")));
        }
        at += size;
    }
    out
}

fn found(all: &[(String, Vec<u8>)], path: &str) -> Vec<u8> {
    let one = all.iter().find(|(name, _)| name == path);
    one.unwrap_or_else(|| panic!("no {path}")).1.clone()
}

#[test]
fn a_stream_is_cut_at_its_start_codes() {
    let stream = [
        0, 0, 0, 1, 0x67, 1, 0, 0, 1, 0x68, 2, 0, 0, 0, 1, 0x65, 3, 0, 0,
    ];
    assert_eq!(units(&stream), [&[0x67, 1][..], &[0x68, 2], &[0x65, 3]]);
    assert!(units(&[]).is_empty() && units(&[0, 0, 1]).is_empty());
    assert!(units(b"no start code").is_empty());
}

#[test]
fn the_size_is_read_from_the_parameter_set() {
    assert_eq!(size(&bytes(SPS)), Some((1920, 1080)));
    assert_eq!(size(&bytes(SMALL)), Some((128, 72)));
    // Cut short, or nonsense, it is no picture and no panic.
    for length in 0..12 {
        assert_eq!(size(&bytes(SPS)[..length]), None);
    }
    for byte in 0..=255 {
        let _ = size(&[&[0x67, 100, 0, 40][..], &[byte; 40]].concat());
        let _ = size(&[&[0x67, 66, 0, 40][..], &[byte; 40]].concat());
    }
}

/// Box for box what go2rtc sends (the apps' `go2rtc_128x72.mp4`), but for
/// the clock and the encoder's name.
#[test]
fn the_start_is_go2rtcs() {
    let (sps, pps) = (bytes(SMALL), bytes("68ce0fc8"));
    let track = Track::of(&[&sps, &pps]).unwrap();
    assert_eq!((track.width, track.height), (128, 72));
    assert_eq!(track.codec, "avc1.42c00a");
    let all = boxes(&track.start, "");
    let names: Vec<&str> = all.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names.join(" "),
        "ftyp moov moov/mvhd moov/trak moov/trak/tkhd moov/trak/mdia moov/trak/mdia/mdhd \
         moov/trak/mdia/hdlr moov/trak/mdia/minf moov/trak/mdia/minf/vmhd \
         moov/trak/mdia/minf/dinf moov/trak/mdia/minf/dinf/dref moov/trak/mdia/minf/stbl \
         moov/trak/mdia/minf/stbl/stsd moov/trak/mdia/minf/stbl/stts \
         moov/trak/mdia/minf/stbl/stsc moov/trak/mdia/minf/stbl/stsz \
         moov/trak/mdia/minf/stbl/stco moov/mvex moov/mvex/trex"
    );
    // mvhd 108, tkhd 92, mdhd 32, hdlr 45, vmhd 20, dref 28, trex 32 whole.
    let size = |path: &str| found(&all, path).len() + 8;
    assert_eq!(
        [
            "moov/mvhd",
            "moov/trak/tkhd",
            "moov/trak/mdia/mdhd",
            "moov/trak/mdia/hdlr"
        ]
        .map(size),
        [108, 92, 32, 45]
    );
    assert_eq!(size("moov/mvex/trex"), 32);
    // The sample entry: 78 bytes, then the settings of the decoder.
    let entry = found(&all, "moov/trak/mdia/minf/stbl/stsd");
    let entry = &boxes(&entry[8..], "")[0].1;
    assert_eq!(entry[24..28], [0, 128, 0, 72]);
    assert_eq!(entry[76..78], [0xff, 0xff]);
    let settings = &boxes(&entry[78..], "")[0];
    assert_eq!(settings.0, "avcC");
    // go2rtc's own avcC, byte for byte, but for the zero that ends its
    // set, which is no part of it.
    assert_eq!(
        settings.1,
        bytes(&format!("0142c00affe10018{SMALL}01000468ce0fc8"))
    );
    assert_eq!(Track::of(&[&sps]), None);
}

#[test]
fn a_fragment_says_where_its_picture_is() {
    let picture = sample(&[&[9, 0xf0], &bytes(SPS), &bytes(PPS), &[6, 5], &[0x65, 1, 2]]);
    assert_eq!(picture, [0, 0, 0, 2, 6, 5, 0, 0, 0, 3, 0x65, 1, 2]);
    let time = 5_000_000_000;
    let all = fragment(7, time, 33_000, true, &picture);
    let parts = boxes(&all, "");
    assert_eq!(found(&parts, "moof/mfhd")[4..], 7u32.to_be_bytes());
    assert_eq!(found(&parts, "moof/traf/tfdt")[4..], time.to_be_bytes());
    let header = found(&parts, "moof/traf/tfhd");
    let word = |at: usize| u32::from_be_bytes(header[at..at + 4].try_into().unwrap());
    // Counted from the moof; one track; how long, how large, and that it
    // needs no other.
    assert_eq!(
        (word(0), word(4), word(8), word(12)),
        (0x2_0038, 1, 33_000, 13)
    );
    assert_eq!(word(16) & 0x1_0000, 0);
    let run = found(&parts, "moof/traf/trun");
    let at = u32::from_be_bytes(run[8..12].try_into().unwrap()) as usize;
    assert_eq!(all[at..], picture);
    let other = boxes(&fragment(8, 0, 1, false, &picture), "");
    assert_eq!(found(&other, "moof/traf/tfhd")[16..20], [1, 1, 0, 0]);
}

#[test]
fn an_uneven_clock_adds_up_and_a_pause_is_left_out() {
    let mut pace = Pace::default();
    // 30 pictures a second whose times jump about by 8 ms.
    let time = |at: i64| at * 33_333 + [0, 8000, -8000, 3000][at as usize % 4];
    let shown: i64 = (0..3000).map(|at| i64::from(pace.lasts(time(at)))).sum();
    assert!((shown - 3000 * 33_333).abs() < 60_000, "{shown}");
    // Ten seconds of nothing, and a clock that begins again.
    for next in [time(3000) + 10_000_000, 0, 33_333] {
        assert!((16_000..70_000).contains(&pace.lasts(next)));
    }
    // Slower pictures are shown for longer.
    let mut slow = Pace::default();
    let last = (0..50).map(|at| slow.lasts(at * 500_000)).last().unwrap();
    assert!((450_000..550_000).contains(&last), "{last}");
}
