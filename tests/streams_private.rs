use std::io::BufReader;

#[test]
#[ignore = "requires private original-runtime stream corpus"]
fn original_stream_corpus() {
    let path = std::env::var_os("TFWR_STREAM_CORPUS").expect("TFWR_STREAM_CORPUS required");
    let file = std::fs::File::open(path).unwrap();
    let result = tfwr_engine::verify_streams::verify(BufReader::new(file)).unwrap();
    println!("{} original stream assertions", result.assertions);
    for (category, count) in result.categories {
        println!("{category}: {count}");
    }
}

#[test]
fn incomplete_stream_evidence_cannot_pass() {
    for source in [
        "",
        "tfwr-streams-v1\n",
        "tfwr-streams-v1\nunknown 1\n",
        "tfwr-streams-v1\nend 0\n",
    ] {
        assert!(tfwr_engine::verify_streams::verify(source.as_bytes()).is_err());
    }
}
