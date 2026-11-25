use tfwr_engine::{case::Culture, collation, verify_collation};
#[test]
fn original_cultural_boundaries() {
    assert_eq!(collation::compare("a", "A", Culture::EnGb), -1);
    assert_eq!(collation::compare("\u{00e6}", "ae", Culture::EnGb), 0);
    assert_eq!(collation::compare("\u{00df}", "ss", Culture::Invariant), 0);
    assert_eq!(collation::compare("", "\0", Culture::EnGb), 0);
    assert_eq!(collation::compare("a", "a\u{0301}", Culture::EnGb), -1);
}
#[test]
fn collation_rejects_incomplete() {
    assert!(verify_collation::verify("tfwr-collation-v1\nend 0\n".as_bytes()).is_err());
}
#[test]
#[ignore = "Requires private original collation corpus"]
fn collation_private_corpus() {
    let path = std::env::var("TFWR_COLLATION_CORPUS").expect("TFWR_COLLATION_CORPUS");
    let f = std::fs::File::open(path).unwrap();
    assert!(
        verify_collation::verify(std::io::BufReader::new(f))
            .unwrap()
            .assertions
            > 100000
    );
}
