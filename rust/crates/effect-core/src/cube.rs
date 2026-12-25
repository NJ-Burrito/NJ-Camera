//! Reads `.cube` colour tables. They are taken as made for ordinary sRGB pictures.
//! Every refusal says what is wrong and what to do.

/// A larger file is refused before it is read.
pub const MAX_CUBE_BYTES: usize = 16 * 1024 * 1024;
const MAX_3D: u32 = 65;
const MAX_1D: u32 = 4096;

#[derive(Clone, Debug, PartialEq)]
pub struct Cube {
    /// Entries along one side (3D), or in the whole table (1D).
    pub size: u32,
    pub one_d: bool,
    pub domain_min: [f32; 3],
    pub domain_max: [f32; 3],
    /// Ten bits a channel, red lowest (`Rgb10a2Unorm`); red changes fastest.
    pub texels: Vec<u32>,
}

fn numbers<const N: usize>(words: &[&str], line: usize) -> Result<[f32; N], String> {
    let bad = || format!("line {line} needs {N} numbers; export the table again");
    if words.len() != N {
        return Err(bad());
    }
    let mut out = [0.0_f32; N];
    for (out, word) in out.iter_mut().zip(words) {
        *out = word.parse().map_err(|_| bad())?;
        if !out.is_finite() {
            return Err(format!(
                "line {line} holds a value that is not a finite number; export the table again"
            ));
        }
    }
    Ok(out)
}

impl Cube {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_CUBE_BYTES {
            return Err("it is larger than 16 MB; export a table of 65 points or less".into());
        }
        let text = String::from_utf8_lossy(bytes);
        let mut size: Option<(u32, bool)> = None;
        let (mut domain_min, mut domain_max) = ([0.0; 3], [1.0; 3]);
        let (mut texels, mut expected) = (Vec::new(), 0usize);
        for (i, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let line_no = i + 1;
            let words: Vec<&str> = line.split_whitespace().take(5).collect();
            let Some(&first) = words.first() else {
                continue;
            };
            if first.starts_with('#') || first == "TITLE" {
                continue;
            }
            if first.parse::<f32>().is_ok() {
                if size.is_none() {
                    return Err(format!(
                        "line {line_no} has numbers before LUT_3D_SIZE or LUT_1D_SIZE; \
                         it is not a .cube table this can read"
                    ));
                }
                if texels.len() == expected {
                    return Err(format!(
                        "it has more than the {expected} rows its size promises; export it again"
                    ));
                }
                let [r, g, b] = numbers::<3>(&words, line_no)?;
                let ten = |v: f32| (v.clamp(0.0, 1.0) * 1023.0 + 0.5) as u32;
                texels.push(ten(r) | ten(g) << 10 | ten(b) << 20 | 3 << 30);
                continue;
            }
            match first {
                "LUT_3D_SIZE" | "LUT_1D_SIZE" => {
                    if size.is_some() {
                        return Err(
                            "it holds two tables (a shaper and a cube); export a single \
                                    3D or 1D table"
                                .into(),
                        );
                    }
                    let one_d = first == "LUT_1D_SIZE";
                    let most = if one_d { MAX_1D } else { MAX_3D };
                    // The size is checked before any memory is reserved for it.
                    let n = words
                        .get(1)
                        .and_then(|w| w.parse::<u32>().ok())
                        .filter(|n| (2..=most).contains(n))
                        .ok_or_else(|| {
                            format!("{first} must be a whole number from 2 to {most}")
                        })?;
                    expected = if one_d { n } else { n * n * n } as usize;
                    texels.reserve_exact(expected);
                    size = Some((n, one_d));
                }
                "DOMAIN_MIN" => domain_min = numbers::<3>(&words[1..], line_no)?,
                "DOMAIN_MAX" => domain_max = numbers::<3>(&words[1..], line_no)?,
                "LUT_1D_INPUT_RANGE" | "LUT_3D_INPUT_RANGE" => {
                    let [low, high] = numbers::<2>(&words[1..], line_no)?;
                    (domain_min, domain_max) = ([low; 3], [high; 3]);
                }
                _ => {
                    return Err(format!(
                        "line {line_no} is not part of a .cube table; choose a .cube file"
                    ));
                }
            }
        }
        let Some((size, one_d)) = size else {
            return Err("it has no LUT_3D_SIZE or LUT_1D_SIZE; choose a .cube file".into());
        };
        if texels.len() != expected {
            return Err(format!(
                "it is cut short: {} of {expected} rows are there; copy or export it again",
                texels.len()
            ));
        }
        if (0..3).any(|c| domain_max[c] - domain_min[c] <= 1e-6) {
            return Err("DOMAIN_MAX must be above DOMAIN_MIN; export the table again".into());
        }
        Ok(Self {
            size,
            one_d,
            domain_min,
            domain_max,
            texels,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO: &str = "0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";

    #[test]
    fn comments_titles_line_ends_domains_and_scientific_numbers_are_read() {
        let text = format!(
            "\u{feff}# made by hand\r\nTITLE \"x\"\r\n\r\nLUT_3D_SIZE 2\r\nDOMAIN_MIN -1e-1 0 0\r\n\
             DOMAIN_MAX 1.0E0 2 1\r\n{}",
            TWO.replace("1 0 0\n", "1.0e+0 0 0E-5\n")
                .replace('\n', "\r\n")
        );
        let cube = Cube::parse(text.as_bytes()).unwrap();
        assert_eq!((cube.size, cube.one_d), (2, false));
        assert_eq!(cube.domain_min, [-0.1, 0.0, 0.0]);
        assert_eq!(cube.domain_max, [1.0, 2.0, 1.0]);
        assert_eq!(cube.texels[1], 1023 | 3 << 30);
        assert_eq!(cube.texels[4], 1023 << 20 | 3 << 30);
        let one = Cube::parse(b"LUT_1D_SIZE 2\nLUT_1D_INPUT_RANGE 0 4\n0 0 0\n2 2 2\n").unwrap();
        assert!(one.one_d && one.domain_max == [4.0; 3] && one.texels[1] == u32::MAX);
    }

    #[test]
    fn hostile_tables_are_refused_in_words() {
        let size = |n: &str| format!("LUT_3D_SIZE {n}\n{TWO}");
        for (text, says) in [
            (String::new(), "no LUT_3D_SIZE"),
            ("\u{0}\u{1}PNG junk".into(), "not part of"),
            (size("0"), "from 2 to 65"),
            (size("66"), "from 2 to 65"),
            (size("4294967295"), "from 2 to 65"),
            (size("-3"), "from 2 to 65"),
            ("LUT_1D_SIZE 4097\n".into(), "from 2 to 4096"),
            (TWO.into(), "before LUT_3D_SIZE"),
            (size("2").replace("1 1 1\n", ""), "cut short: 7 of 8"),
            (size("2").replace("1 1 1\n", "1 1"), "needs 3 numbers"),
            (size("2") + "1 1 1\n", "more than the 8"),
            (size("2").replace("1 1 1", "nan 1 1"), "finite"),
            (size("2").replace("1 1 1", "inf 1 1"), "finite"),
            (size("2").replace("1 1 1", "1e99 1 1"), "finite"),
            (size("2").replace("1 1 1", "1 1 1 1"), "needs 3 numbers"),
            ("DOMAIN_MAX 0 0 0\n".to_owned() + &size("2"), "DOMAIN_MAX"),
            ("LUT_1D_SIZE 2\n".to_owned() + &size("2"), "two tables"),
        ] {
            let error = Cube::parse(text.as_bytes()).unwrap_err();
            assert!(error.contains(says), "{text:?}: {error}");
        }
        let large = vec![b'#'; MAX_CUBE_BYTES + 1];
        assert!(Cube::parse(&large).unwrap_err().contains("16 MB"));
    }
}
