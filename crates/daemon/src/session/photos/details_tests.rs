//! Unit tests of `details.rs` and `boxes.rs`: each format the reference
//! reads, built in memory by `samples.rs` and read back from a temporary file
//! (reference `tests/test_own_photo_search.py` `DetailsTest`).
use super::*;
use crate::session::photos::samples::{self, Exif};
use chrono::{Local, TimeZone};

fn read_bytes(data: &[u8]) -> Details {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), data).unwrap();
    read(file.path())
}
fn near(a: Option<f64>, b: f64) -> bool {
    a.is_some_and(|a| (a - b).abs() < 1e-4)
}

#[test]
fn exif_in_each_photo_format() {
    let big = Exif {
        big_endian: true,
        ..Exif::default()
    };
    for (name, data) in [
        ("jpeg", samples::jpeg(&Exif::default())),
        ("big-endian jpeg", samples::jpeg(&big)),
        ("tiff raw", samples::tiff(&Exif::default())),
        ("heic", samples::heic(&Exif::default())),
    ] {
        let found = read_bytes(&data);
        assert_eq!(found.taken, "2023-07-04T15:20:11", "{name}");
        assert!(
            near(found.lat, 48.8566) && near(found.lon, 2.3522),
            "{name}: {found:?}"
        );
        assert_eq!(found.camera, "Canon EOS 80D", "{name}");
    }
    assert_eq!(
        read_bytes(&samples::png()),
        Details {
            taken: "2021-02-03T04:05:06".into(),
            ..Details::default()
        }
    );
    assert_eq!(read_bytes(&samples::webp()).camera, "Google Pixel 8");
}

#[test]
fn southern_and_western_positions_and_padded_times() {
    let found = read_bytes(&samples::jpeg(&Exif {
        gps: Some((-33.8688, -70.6693)),
        taken: "2016:09:28 16:52: 4",
        ..Exif::default()
    }));
    assert_eq!(found.taken, "2016-09-28T16:52:04");
    assert!(found.lat.unwrap() < 0. && found.lon.unwrap() < 0.);
}

#[test]
fn videos_carry_their_time_place_and_apple_camera() {
    let moment = chrono::Utc.with_ymd_and_hms(2023, 7, 4, 12, 0, 0).unwrap();
    let found = read_bytes(&samples::mp4(moment.timestamp(), "+48.8566+002.3522/"));
    let local = moment.with_timezone(&Local).naive_local();
    assert_eq!(found.taken, local.format("%Y-%m-%dT%H:%M:%S").to_string());
    assert_eq!((found.lat, found.lon), (Some(48.8566), Some(2.3522)));
    assert_eq!(
        read_bytes(&samples::apple_mov()),
        Details {
            taken: "2025-12-24T18:30:05".into(),
            lat: Some(36.6002),
            lon: Some(-121.8947),
            camera: "Apple iPhone 15".into(),
        }
    );
}

#[test]
fn damaged_or_other_files_give_empty_details() {
    let jpeg = samples::jpeg(&Exif::default());
    let heic = samples::heic(&Exif::default());
    let mut huge = samples::r#box(b"ftyp", b"isom");
    huge.extend(999_999u32.to_be_bytes());
    huge.extend(b"moov");
    for data in [
        &jpeg[..60],
        b"\xff\xd8\xff\xe1\xff\xff",
        &heic[..40],
        b"not a photo",
        b"",
        &huge,
    ] {
        assert_eq!(
            read_bytes(data),
            Details::default(),
            "{:?}",
            &data[..data.len().min(12)]
        );
    }
    let island = samples::jpeg(&Exif {
        gps: Some((0., 0.)),
        ..Exif::default()
    });
    assert_eq!(read_bytes(&island).lat, None, "null island means unknown");
}

#[test]
fn dates_and_cameras_follow_the_reference() {
    assert_eq!(date("2023-07-04T15:20:11"), "2023-07-04T15:20:11");
    assert_eq!(date("2023:02:30 10:00:00"), "", "not a real date");
    assert_eq!(date("0000:00:00 00:00:00"), "");
    assert_eq!(camera("Canon", "Canon EOS 80D"), "Canon EOS 80D");
    assert_eq!(camera("NIKON CORPORATION", "NIKON Z 6"), "NIKON Z 6");
    assert_eq!(camera("samsung", "Galaxy S26"), "samsung Galaxy S26");
    assert_eq!(camera("", "Pixel"), "Pixel");
}

#[test]
fn a_fifo_or_folder_is_not_read() {
    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().join("pipe.jpg");
    nix::unistd::mkfifo(&fifo, nix::sys::stat::Mode::S_IRWXU).unwrap();
    assert_eq!(read(&fifo), Details::default());
    assert_eq!(read(dir.path()), Details::default());
}
