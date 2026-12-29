pub fn encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn decode(value: &str) -> Option<Vec<u8>> {
    let bytes = value.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| Some((decode_nibble(pair[0])? << 4) | decode_nibble(pair[1])?))
        .collect()
}

fn decode_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::empty(&[], "")]
    #[case::single_zero(&[0x00], "00")]
    #[case::single_ff(&[0xff], "ff")]
    #[case::lowercase_padded(&[0x0a, 0xbc], "0abc")]
    #[case::multi(&[0xde, 0xad, 0xbe, 0xef], "deadbeef")]
    fn encode_cases(#[case] input: &[u8], #[case] expected: &str) {
        assert_eq!(encode(input), expected);
    }

    #[rstest]
    #[case::empty("", Some(Vec::new()))]
    #[case::lowercase_padded("0abc", Some(vec![0x0a, 0xbc]))]
    #[case::odd_length("0", None)]
    #[case::invalid_character("0g", None)]
    #[case::uppercase("0A", None)]
    fn decode_cases(#[case] input: &str, #[case] expected: Option<Vec<u8>>) {
        assert_eq!(decode(input), expected);
    }
}
