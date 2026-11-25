use tfwr_engine::{opensimplex::OpenSimplexNoise, verify_noise};
#[test]
fn original_noise_boundaries() {
    let n = OpenSimplexNoise::new(0);
    assert_eq!(n.evaluate2(0.0, 0.0).unwrap().to_bits(), 0);
    assert_eq!(
        n.evaluate3(0.0, 0.0, 0.0).unwrap().to_bits(),
        0x324027c45979c952
    );
    assert_eq!(n.evaluate2(0.0, 1.0).unwrap().to_bits(), 0xbfe477530bddd925);
    assert_eq!(n.evaluate2(1e20, 1e20).unwrap().to_bits(), 0);
}
#[test]
fn noise_rejects_incomplete_evidence() {
    assert!(verify_noise::verify("tfwr-noise-v1\nend 0\n".as_bytes()).is_err());
}
#[test]
#[ignore = "Requires private original Utils noise corpus"]
fn noise_private_corpus() {
    let path = std::env::var("TFWR_NOISE_CORPUS").expect("TFWR_NOISE_CORPUS");
    let f = std::fs::File::open(path).unwrap();
    let result = verify_noise::verify(std::io::BufReader::new(f)).unwrap();
    assert!(result.assertions > 100000);
}
