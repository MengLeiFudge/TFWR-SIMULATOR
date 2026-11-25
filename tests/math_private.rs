use tfwr_engine::{exact_math, verify_math};
#[test]
fn math_known_boundaries() {
    assert_eq!(exact_math::pow(0.7, 395.0).to_bits(), 0x333aca1dde1859a3);
    assert_eq!(
        exact_math::pow(f64::from_bits(0x7ff0000000000001), 0.0).to_bits(),
        0x7ff8000000000001
    );
    assert_eq!(
        exact_math::pow(-0.0, -3.0).to_bits(),
        f64::NEG_INFINITY.to_bits()
    );
    assert_eq!(exact_math::log10(1.0).to_bits(), 0);
    assert_eq!(exact_math::ln(-0.0).to_bits(), f64::NEG_INFINITY.to_bits());
    assert_eq!(exact_math::pow(2.0, -1074.0).to_bits(), 1);
}
#[test]
fn math_rejects_incomplete_evidence() {
    assert!(verify_math::verify("tfwr-math-v1\nend 0\n".as_bytes()).is_err());
}
#[test]
#[ignore = "Requires privately captured original runtime math corpus"]
fn math_private_corpus() {
    let path = std::env::var("TFWR_MATH_CORPUS").expect("TFWR_MATH_CORPUS");
    let f = std::fs::File::open(path).unwrap();
    let result = verify_math::verify(std::io::BufReader::new(f)).unwrap();
    assert!(result.assertions > 100000);
}
