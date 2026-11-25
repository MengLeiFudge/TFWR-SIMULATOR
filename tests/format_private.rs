use tfwr_engine::{format, verify_format};
#[test]
fn original_decimal_rounding() {
    assert_eq!(format::nice(1.005), "1.01");
    assert_eq!(format::nice(-0.004), "0");
    assert_eq!(format::general(-0.0), "0");
    assert_eq!(format::nice(123456789012344.5), "123456789012345");
    assert_eq!(format::general(123456789012344.5), "123456789012345");
    assert_eq!(format::general(1e-5), "1E-05");
    assert_eq!(format::general(1e-4), "0.0001");
    assert_eq!(format::nice(f64::INFINITY), "Infinity");
}
#[test]
fn formatting_rejects_incomplete() {
    assert!(verify_format::verify("tfwr-format-v1\nend 0\n".as_bytes()).is_err());
}
#[test]
#[ignore = "Requires private original formatting corpus"]
fn format_private_corpus() {
    let path = std::env::var("TFWR_FORMAT_CORPUS").expect("TFWR_FORMAT_CORPUS");
    let f = std::fs::File::open(path).unwrap();
    assert!(
        verify_format::verify(std::io::BufReader::new(f))
            .unwrap()
            .assertions
            > 100000
    );
}
