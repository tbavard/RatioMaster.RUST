use ratiomaster_core::torrent::TorrentMetadata;
use sha1::{Digest, Sha1};

fn join(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

fn single_file_info() -> Vec<u8> {
    join(&[
        b"d6:lengthi1000e4:name9:movie.mkv12:piece lengthi16384e6:pieces40:",
        &[0; 40],
        b"e",
    ])
}

fn torrent_with(info: &[u8], extra: &str) -> Vec<u8> {
    join(&[b"d", extra.as_bytes(), b"4:info", info, b"e"])
}

fn torrent(info: &[u8]) -> Vec<u8> {
    torrent_with(info, "8:announce25:http://t.example/announce")
}

#[test]
fn reads_a_single_file_torrent() {
    let torrent = TorrentMetadata::parse(&torrent(&single_file_info())).unwrap();
    assert_eq!(torrent.name, "movie.mkv");
    assert_eq!(torrent.total_length, 1000);
    assert_eq!(torrent.piece_length, 16384);
    assert_eq!(torrent.piece_count, 2);
    assert_eq!(torrent.announce().as_str(), "http://t.example/announce");
    assert_eq!(torrent.files.len(), 1);
    assert!(!torrent.is_private);
}

#[test]
fn info_hash_is_the_sha1_of_the_original_info_bytes() {
    let info = single_file_info();
    let torrent = TorrentMetadata::parse(&torrent(&info)).unwrap();
    assert_eq!(torrent.info_hash, <[u8; 20]>::from(Sha1::digest(&info)));
    assert_eq!(torrent.info_hash_hex().len(), 40);
    assert_eq!(torrent.info_hash_hex(), torrent.info_hash_hex().to_uppercase());
}

#[test]
fn info_hash_ignores_key_ordering_normalisation() {
    let info = join(&[
        b"d4:name1:a6:lengthi5e12:piece lengthi16384e6:pieces20:",
        &[0; 20],
        b"e",
    ]);
    let torrent = TorrentMetadata::parse(&torrent(&info)).unwrap();
    assert_eq!(torrent.info_hash, <[u8; 20]>::from(Sha1::digest(&info)));
}

#[test]
fn reads_a_multi_file_torrent() {
    let info = join(&[
        b"d5:filesld6:lengthi300e4:pathl3:dir5:a.txteed6:lengthi200e4:pathl5:b.txteee4:name4:pack12:piece lengthi16384e6:pieces20:",
        &[0; 20],
        b"e",
    ]);
    let torrent = TorrentMetadata::parse(&torrent(&info)).unwrap();
    assert_eq!(torrent.total_length, 500);
    let paths: Vec<_> = torrent.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["dir/a.txt", "b.txt"]);
}

#[test]
fn prefers_utf8_names() {
    let info = join(&[
        b"d6:lengthi5e4:name1:a10:name.utf-81:b12:piece lengthi16384e6:pieces20:",
        &[0; 20],
        b"e",
    ]);
    assert_eq!(TorrentMetadata::parse(&torrent(&info)).unwrap().name, "b");
}

#[test]
fn collects_trackers_from_announce_list_without_duplicates() {
    let extra = "8:announce25:http://t.example/announce13:announce-listll25:http://t.example/announceel19:https://u.example/aee";
    let torrent = TorrentMetadata::parse(&torrent_with(&single_file_info(), extra)).unwrap();
    let trackers: Vec<_> = torrent.trackers.iter().map(|t| t.as_str()).collect();
    assert_eq!(trackers, ["http://t.example/announce", "https://u.example/a"]);
}

#[test]
fn accepts_a_torrent_with_only_an_announce_list() {
    let torrent = TorrentMetadata::parse(&torrent_with(
        &single_file_info(),
        "13:announce-listll19:https://u.example/aee",
    ))
    .unwrap();
    assert_eq!(torrent.announce().as_str(), "https://u.example/a");
}

#[test]
fn keeps_http_and_udp_trackers_and_ignores_the_others() {
    let extra = "8:announce22:udp://t.example:80/ann13:announce-listll19:https://u.example/ael17:wss://w.example/xee";
    let torrent = TorrentMetadata::parse(&torrent_with(&single_file_info(), extra)).unwrap();
    let schemes: Vec<_> = torrent.trackers.iter().map(|t| t.scheme().to_owned()).collect();
    assert_eq!(schemes, ["udp", "https"]);
}

#[test]
fn explains_which_trackers_are_supported_when_none_is() {
    let error =
        TorrentMetadata::parse(&torrent_with(&single_file_info(), "8:announce17:wss://w.example/x")).unwrap_err();
    assert!(error.0.contains("HTTP"));
    assert!(error.0.contains("UDP"));
}

#[test]
fn rejects_a_negative_length() {
    let info = join(&[
        b"d6:lengthi-5e4:name1:a12:piece lengthi16384e6:pieces20:",
        &[0; 20],
        b"e",
    ]);
    assert!(TorrentMetadata::parse(&torrent(&info)).is_err());
}

#[test]
fn rejects_a_file_list_whose_total_overflows() {
    let huge = i64::MAX;
    let head = format!(
        "d5:filesld6:lengthi{huge}e4:pathl1:aeed6:lengthi{huge}e4:pathl1:beee4:name1:p12:piece lengthi16384e6:pieces20:"
    );
    let info = join(&[head.as_bytes(), &[0; 20], b"e"]);
    let error = TorrentMetadata::parse(&torrent(&info)).unwrap_err();
    assert_eq!(error.0, "The torrent describes an impossible total size.");
}

#[test]
fn flags_private_torrents() {
    let info = join(&[
        b"d6:lengthi5e4:name1:a12:piece lengthi16384e6:pieces20:",
        &[0; 20],
        b"7:privatei1ee",
    ]);
    assert!(TorrentMetadata::parse(&torrent(&info)).unwrap().is_private);
}

#[test]
fn rejects_a_torrent_without_tracker() {
    let error = TorrentMetadata::parse(&torrent_with(&single_file_info(), "")).unwrap_err();
    assert_eq!(error.0, "The torrent does not declare any tracker.");
}

#[test]
fn rejects_a_torrent_without_info() {
    let error = TorrentMetadata::parse(b"d8:announce25:http://t.example/announcee").unwrap_err();
    assert_eq!(error.0, "The torrent has no 'info' dictionary.");
}

#[test]
fn rejects_damaged_piece_hashes() {
    let info = join(&[b"d6:lengthi5e4:name1:a12:piece lengthi16384e6:pieces5:", &[0; 5], b"e"]);
    assert_eq!(
        TorrentMetadata::parse(&torrent(&info)).unwrap_err().0,
        "The piece hashes are damaged."
    );
}

#[test]
fn rejects_data_that_is_not_bencode() {
    let error = TorrentMetadata::parse(b"not a torrent").unwrap_err();
    assert!(error.0.starts_with("The file is not a valid torrent: "));
}
