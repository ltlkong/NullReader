//! The bound on what comes out of a compressed file.

use std::io::Read;

use super::*;

#[test]
fn a_capped_reader_passes_its_bound_and_fails_past_it() {
    let ten = [b'x'; 10];
    let mut read = Vec::new();
    let mut capped = Capped {
        inner: &ten[..],
        left: 10,
    };
    assert_eq!(capped.read_to_end(&mut read).unwrap(), 10);
    let mut capped = Capped {
        inner: &ten[..],
        left: 9,
    };
    let err = capped.read_to_end(&mut Vec::new()).unwrap_err();
    assert!(matches!(
        unread(&err),
        ParseError::TooLarge(why)
            if why == "the compressed sitemap holds, decompressed, more than the sitemap protocol's 52428800 bytes"
    ));
}

#[test]
fn another_failure_to_read_is_a_file_that_does_not_decompress() {
    let err = std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "unexpected end of file");
    assert!(matches!(
        unread(&err),
        ParseError::Convert(why) if why == "the compressed sitemap does not decompress: unexpected end of file"
    ));
}
