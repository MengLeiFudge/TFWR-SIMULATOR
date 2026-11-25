use tfwr_engine::{
    case::{self, Culture},
    verify_case,
};
#[test]
fn original_utf16_casing() {
    assert_eq!(
        case::lower("\u{0130}I\u{212a}\u{03a3}\u{00df}", Culture::Invariant),
        "\u{0130}i\u{212a}\u{03c3}\u{00df}"
    );
    assert_eq!(
        case::lower("\u{0130}I\u{212a}\u{03a3}\u{00df}", Culture::EnGb),
        "iik\u{03c3}\u{00df}"
    );
    assert_eq!(
        case::lower_utf16(&[0xd801, 0xdc00, 0xd800], Culture::EnGb),
        [0xd801, 0xdc00, 0xd800]
    );
}
#[test]
fn case_rejects_incomplete() {
    assert!(verify_case::verify("tfwr-case-v1\nend 65536 4\n".as_bytes()).is_err());
}
#[test]
#[ignore = "Requires complete private original case corpus"]
fn case_private_corpus() {
    let path = std::env::var("TFWR_CASE_CORPUS").expect("TFWR_CASE_CORPUS");
    let f = std::fs::File::open(path).unwrap();
    assert_eq!(
        verify_case::verify(std::io::BufReader::new(f))
            .unwrap()
            .assertions,
        262160
    );
}
