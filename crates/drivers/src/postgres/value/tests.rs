use super::temporal::MICROS_PER_DAY;
use super::*;

fn cell(ty: &Type, raw: &[u8]) -> Cell {
    match decode(ty, Some(raw), 4096) {
        Decoded::Cell(cell) => cell,
        Decoded::ServerText => panic!("not decoded"),
    }
}

fn numeric_bytes(weight: i16, sign: u16, dscale: u16, digits: &[u16]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(digits.len() as u16).to_be_bytes());
    out.extend_from_slice(&weight.to_be_bytes());
    out.extend_from_slice(&sign.to_be_bytes());
    out.extend_from_slice(&dscale.to_be_bytes());
    for d in digits {
        out.extend_from_slice(&d.to_be_bytes());
    }
    out
}

#[test]
fn numerics_keep_every_digit() {
    let n = |w, s, d, digits: &[u16]| {
        numeric(&numeric_bytes(w, s, d, digits), 4096)
            .expect("numeric")
            .text
    };
    assert_eq!(n(0, 0, 0, &[]), "0");
    assert_eq!(n(0, 0, 2, &[]), "0.00");
    assert_eq!(n(1, 0, 0, &[1, 2345]), "12345");
    assert_eq!(n(1, 0, 0, &[1, 0]), "10000");
    assert_eq!(n(2, 0, 0, &[1]), "100000000");
    assert_eq!(n(0, 0x4000, 3, &[12, 3400]), "-12.340");
    assert_eq!(n(-1, 0, 4, &[5]), "0.0005");
    assert_eq!(n(-2, 0, 8, &[5]), "0.00000005");
    assert_eq!(
        n(-1, 0, 18, &[1234, 5678, 9012, 3456, 7800]),
        "0.123456789012345678"
    );
    assert_eq!(
        n(4, 0, 12, &[12, 3456, 7890, 1234, 5678, 9012, 3456, 7800]),
        "123456789012345678.901234567800"
    );
    assert_eq!(n(0, 0xC000, 0, &[]), "NaN");
    assert_eq!(n(0, 0xD000, 0, &[]), "Infinity");
    assert_eq!(n(0, 0xF000, 0, &[]), "-Infinity");
    assert!(numeric(&numeric_bytes(0, 0, 0, &[10_000]), 64).is_none());
    assert!(numeric(&numeric_bytes(0, 7, 0, &[1]), 64).is_none());
    assert!(numeric(&[0, 1, 0, 0, 0, 0, 0, 0], 64).is_none());
    assert!(numeric(&numeric_bytes(0, 0, 20_000, &[1]), 64).is_none());
}

#[test]
fn dates_cover_before_the_common_era_and_beyond_9999() {
    let at = |days: i32| date(&days.to_be_bytes()).expect("date");
    assert_eq!(at(0), "2000-01-01");
    assert_eq!(at(9_487), "2025-12-22");
    assert_eq!(at(-1), "1999-12-31");
    assert_eq!(at(i32::MAX), "infinity");
    assert_eq!(at(i32::MIN), "-infinity");
    // 0001-01-01 is day -730119; one day earlier is 0001-12-31 BC.
    assert_eq!(at(-730_119), "0001-01-01");
    assert_eq!(at(-730_120), "0001-12-31 BC");
    assert_eq!(at(-2_451_545), "4714-11-24 BC");
    assert_eq!(at(2_921_939), "9999-12-31");
    assert_eq!(at(2_921_940), "10000-01-01");
    assert_eq!(at(2_145_031_960_i32 / 1000), at(2_145_031));
}

#[test]
fn timestamps() {
    let ts = |micros: i64, zoned| timestamp(&micros.to_be_bytes(), zoned).expect("timestamp");
    assert_eq!(ts(0, true), "2000-01-01T00:00:00Z");
    assert_eq!(ts(0, false), "2000-01-01T00:00:00");
    assert_eq!(ts(1_500_000, false), "2000-01-01T00:00:01.5");
    assert_eq!(ts(-1, true), "1999-12-31T23:59:59.999999Z");
    assert_eq!(ts(i64::MAX, true), "infinity");
    assert_eq!(ts(i64::MIN, false), "-infinity");
    assert_eq!(
        ts(-730_120 * MICROS_PER_DAY + 3_600_000_000, true),
        "0001-12-31 01:00:00+00 BC"
    );
    assert_eq!(
        ts(2_921_940 * MICROS_PER_DAY, false),
        "10000-01-01 00:00:00"
    );
}

#[test]
fn times_and_intervals() {
    assert_eq!(
        time(&45_296_123_456_i64.to_be_bytes()).as_deref(),
        Some("12:34:56.123456")
    );
    assert_eq!(
        time(&MICROS_PER_DAY.to_be_bytes()).as_deref(),
        Some("24:00:00")
    );
    assert!(time(&(-1_i64).to_be_bytes()).is_none());
    let mut tz = 3_600_000_000_i64.to_be_bytes().to_vec();
    tz.extend_from_slice(&(-19_800_i32).to_be_bytes());
    assert_eq!(timetz(&tz).as_deref(), Some("01:00:00+05:30"));
    let mut tz = 0_i64.to_be_bytes().to_vec();
    tz.extend_from_slice(&18_000_i32.to_be_bytes());
    assert_eq!(timetz(&tz).as_deref(), Some("00:00:00-05:00"));

    let iv = |micros: i64, days: i32, months: i32| {
        let mut raw = micros.to_be_bytes().to_vec();
        raw.extend_from_slice(&days.to_be_bytes());
        raw.extend_from_slice(&months.to_be_bytes());
        interval(&raw).expect("interval")
    };
    assert_eq!(iv(0, 0, 0), "PT0S");
    assert_eq!(iv(0, 3, 14), "P1Y2M3D");
    assert_eq!(iv(14_706_500_000, 0, 0), "PT4H5M6.5S");
    assert_eq!(iv(-90_000_000, -2, -1), "P-1M-2DT-1M-30S");
    assert_eq!(iv(i64::MAX, i32::MAX, i32::MAX), "infinity");
    assert_eq!(iv(i64::MIN, i32::MIN, i32::MIN), "-infinity");
}

#[test]
fn floats_use_the_shortest_text_of_their_own_width() {
    assert_eq!(
        cell(&Type::FLOAT4, &0.1_f32.to_be_bytes()),
        Cell::Float { v: "0.1".into() }
    );
    assert_eq!(
        cell(&Type::FLOAT8, &(0.1_f64 + 0.2).to_be_bytes()),
        Cell::Float {
            v: "0.30000000000000004".into()
        }
    );
    assert_eq!(
        cell(&Type::FLOAT8, &f64::NAN.to_be_bytes()),
        Cell::Float { v: "NaN".into() }
    );
    assert_eq!(
        cell(&Type::FLOAT4, &f32::NEG_INFINITY.to_be_bytes()),
        Cell::Float {
            v: "-Infinity".into()
        }
    );
    assert_eq!(
        cell(&Type::FLOAT8, &(-0.0_f64).to_be_bytes()),
        Cell::Float { v: "-0.0".into() }
    );
    assert_eq!(
        cell(&Type::FLOAT8, &5e-324_f64.to_be_bytes()),
        Cell::Float { v: "5e-324".into() }
    );
}

#[test]
fn text_is_cut_on_a_character_boundary_and_reports_its_full_size() {
    let text = "aé名🚀".repeat(10);
    for max in 0..=text.len() {
        let Decoded::Cell(Cell::Text {
            v,
            truncated,
            bytes,
        }) = decode(&Type::TEXT, Some(text.as_bytes()), max)
        else {
            panic!("text");
        };
        assert!(text.starts_with(&v), "{max}");
        assert!(v.len() <= max);
        assert_eq!(truncated, max < text.len());
        assert_eq!(bytes, text.len() as u64);
    }
    let Decoded::Cell(Cell::Text { v, .. }) = decode(&Type::TEXT, Some(b"ab\xffcd"), 100) else {
        panic!("text");
    };
    assert_eq!(v, "ab\u{fffd}cd");
}

#[test]
fn json_that_does_not_fit_the_preview_becomes_text() {
    assert_eq!(
        cell(&Type::JSON, br#"{"a":1}"#),
        Cell::Json {
            v: r#"{"a":1}"#.into()
        }
    );
    let mut jsonb = vec![1];
    jsonb.extend_from_slice(br#"[1,2]"#);
    assert_eq!(cell(&Type::JSONB, &jsonb), Cell::Json { v: "[1,2]".into() });
    let Decoded::Cell(Cell::Text {
        truncated, bytes, ..
    }) = decode(&Type::JSON, Some(br#"{"a":1234567}"#), 4)
    else {
        panic!("text");
    };
    assert!(truncated);
    assert_eq!(bytes, 13);
    assert_eq!(
        decode(&Type::JSONB, Some(&[9, b'1']), 100),
        Decoded::ServerText
    );
}

fn array(elem: u32, dims: &[(i32, i32)], items: &[Option<&[u8]>]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(dims.len() as i32).to_be_bytes());
    out.extend_from_slice(&i32::from(items.iter().any(Option::is_none)).to_be_bytes());
    out.extend_from_slice(&elem.to_be_bytes());
    for (len, lower) in dims {
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(&lower.to_be_bytes());
    }
    for item in items {
        match item {
            Some(bytes) => {
                out.extend_from_slice(&(bytes.len() as i32).to_be_bytes());
                out.extend_from_slice(bytes);
            }
            None => out.extend_from_slice(&(-1_i32).to_be_bytes()),
        }
    }
    out
}

#[test]
fn arrays_render_as_postgres_literals() {
    let one = 1_i32.to_be_bytes();
    let two = 2_i32.to_be_bytes();
    let raw = array(Type::INT4.oid(), &[(3, 1)], &[Some(&one), None, Some(&two)]);
    assert_eq!(cell(&Type::INT4_ARRAY, &raw), Cell::text("{1,NULL,2}"));
    let raw = array(
        Type::INT4.oid(),
        &[(2, 1), (2, 1)],
        &[Some(&one), Some(&two), Some(&two), Some(&one)],
    );
    assert_eq!(cell(&Type::INT4_ARRAY, &raw), Cell::text("{{1,2},{2,1}}"));
    let raw = array(Type::INT4.oid(), &[(2, 0)], &[Some(&one), Some(&two)]);
    assert_eq!(cell(&Type::INT4_ARRAY, &raw), Cell::text("[0:1]={1,2}"));
    let raw = array(Type::INT4.oid(), &[], &[]);
    assert_eq!(cell(&Type::INT4_ARRAY, &raw), Cell::text("{}"));
    let raw = array(
        Type::TEXT.oid(),
        &[(6, 1)],
        &[
            Some(b"a b"),
            Some(b""),
            Some(b"NULL"),
            Some(b"q\"u\\o"),
            Some(b"x,y"),
            Some(b"plain"),
        ],
    );
    assert_eq!(
        cell(&Type::TEXT_ARRAY, &raw),
        Cell::text(r#"{"a b","","NULL","q\"u\\o","x,y",plain}"#)
    );
    // A mismatched element type, a short body or an absurd count is handed to the server.
    assert_eq!(
        decode(
            &Type::TEXT_ARRAY,
            Some(&array(Type::INT4.oid(), &[(1, 1)], &[Some(&one)])),
            99
        ),
        Decoded::ServerText
    );
    assert_eq!(
        decode(
            &Type::INT4_ARRAY,
            Some(&array(Type::INT4.oid(), &[(1_000_000, 1)], &[Some(&one)])),
            99
        ),
        Decoded::ServerText
    );
    assert_eq!(
        decode(&Type::INT4_ARRAY, Some(&[0, 0]), 99),
        Decoded::ServerText
    );
    let mut deep = array(Type::INT4.oid(), &[(1, 1)], &[Some(&one)]);
    deep[0..4].copy_from_slice(&99_i32.to_be_bytes());
    assert_eq!(
        decode(&Type::INT4_ARRAY, Some(&deep), 99),
        Decoded::ServerText
    );
}

#[test]
fn ranges_and_multiranges() {
    let int = |v: i32| v.to_be_bytes();
    let mut raw = vec![0x02]; // lower inclusive, upper exclusive
    raw.extend_from_slice(&4_i32.to_be_bytes());
    raw.extend_from_slice(&int(1));
    raw.extend_from_slice(&4_i32.to_be_bytes());
    raw.extend_from_slice(&int(10));
    assert_eq!(cell(&Type::INT4_RANGE, &raw), Cell::text("[1,10)"));
    assert_eq!(cell(&Type::INT4_RANGE, &[0x01]), Cell::text("empty"));
    let mut open = vec![0x08 | 0x04]; // lower unbounded, upper inclusive
    open.extend_from_slice(&4_i32.to_be_bytes());
    open.extend_from_slice(&int(-5));
    assert_eq!(cell(&Type::INT4_RANGE, &open), Cell::text("(,-5]"));
    assert_eq!(cell(&Type::INT4_RANGE, &[0x18]), Cell::text("(,)"));
    let mut multi = 2_i32.to_be_bytes().to_vec();
    for body in [&raw[..], &[0x01][..]] {
        multi.extend_from_slice(&(body.len() as i32).to_be_bytes());
        multi.extend_from_slice(body);
    }
    assert_eq!(
        cell(&Type::INT4MULTI_RANGE, &multi),
        Cell::text("{[1,10),empty}")
    );
    assert_eq!(
        decode(&Type::INT4_RANGE, Some(&[0x02, 0, 0]), 9),
        Decoded::ServerText
    );
}

#[test]
fn records_quote_what_postgres_quotes() {
    let mut raw = 3_i32.to_be_bytes().to_vec();
    for (oid, body) in [
        (Type::INT4.oid(), Some(&7_i32.to_be_bytes()[..])),
        (Type::TEXT.oid(), Some(&b"a \"b\" c"[..])),
        (Type::TEXT.oid(), None),
    ] {
        raw.extend_from_slice(&oid.to_be_bytes());
        match body {
            Some(bytes) => {
                raw.extend_from_slice(&(bytes.len() as i32).to_be_bytes());
                raw.extend_from_slice(bytes);
            }
            None => raw.extend_from_slice(&(-1_i32).to_be_bytes()),
        }
    }
    assert_eq!(cell(&Type::RECORD, &raw), Cell::text(r#"(7,"a ""b"" c",)"#));
}

#[test]
fn network_bit_and_small_types() {
    assert_eq!(
        cell(&Type::INET, &[2, 32, 0, 4, 10, 0, 0, 1]),
        Cell::text("10.0.0.1")
    );
    assert_eq!(
        cell(&Type::INET, &[2, 24, 0, 4, 10, 0, 0, 1]),
        Cell::text("10.0.0.1/24")
    );
    assert_eq!(
        cell(&Type::CIDR, &[2, 8, 1, 4, 10, 0, 0, 0]),
        Cell::text("10.0.0.0/8")
    );
    let mut v6 = vec![3, 128, 0, 16];
    v6.extend_from_slice(&[0; 15]);
    v6.push(1);
    assert_eq!(cell(&Type::INET, &v6), Cell::text("::1"));
    assert_eq!(
        cell(&Type::MACADDR, &[8, 0, 0x2b, 1, 2, 3]),
        Cell::text("08:00:2b:01:02:03")
    );
    assert_eq!(
        cell(&Type::VARBIT, &[0, 0, 0, 5, 0b1011_0000]),
        Cell::text("10110")
    );
    assert_eq!(
        cell(
            &Type::UUID,
            &[
                0x12, 0x3e, 0x45, 0x67, 0xe8, 0x9b, 0x12, 0xd3, 0xa4, 0x56, 0x42, 0x66, 0x14, 0x17,
                0x40, 0
            ]
        ),
        Cell::Uuid {
            v: "123e4567-e89b-12d3-a456-426614174000".into()
        }
    );
    assert_eq!(
        cell(&Type::PG_LSN, &0x16B3_74D8_u64.to_be_bytes()),
        Cell::text("0/16B374D8")
    );
    assert_eq!(cell(&Type::TID, &[0, 0, 0, 5, 0, 3]), Cell::text("(5,3)"));
    assert_eq!(cell(&Type::CHAR, b"x"), Cell::text("x"));
    assert_eq!(cell(&Type::CHAR, &[0xE9]), Cell::text("\\351"));
    assert_eq!(cell(&Type::BYTEA, &[1, 2, 3]), Cell::Bytes { size: 3 });
    assert_eq!(
        cell(&Type::INT8, &i64::MIN.to_be_bytes()),
        Cell::int(i64::MIN)
    );
    assert_eq!(
        cell(&Type::OID, &u32::MAX.to_be_bytes()),
        Cell::Int {
            v: "4294967295".into()
        }
    );
    assert_eq!(
        cell(&Type::XID8, &u64::MAX.to_be_bytes()),
        Cell::Int {
            v: u64::MAX.to_string()
        }
    );
    assert_eq!(cell(&Type::BOOL, &[1]), Cell::Bool { v: true });
    assert_eq!(decode(&Type::INT4, Some(&[1, 2]), 9), Decoded::ServerText);
    assert_eq!(decode(&Type::INT4, None, 9), Decoded::Cell(Cell::Null));
    assert_eq!(
        decode(&Type::TS_VECTOR, Some(&[0; 4]), 9),
        Decoded::ServerText
    );
}

#[test]
fn column_types_and_names() {
    assert_eq!(column_type(&Type::INT4), ColumnType::Int);
    assert_eq!(column_type(&Type::NUMERIC), ColumnType::Decimal);
    assert_eq!(column_type(&Type::TIMESTAMPTZ), ColumnType::Timestamp);
    assert_eq!(column_type(&Type::INT4_ARRAY), ColumnType::Text);
    assert_eq!(column_type(&Type::BYTEA), ColumnType::Bytes);
    assert_eq!(type_name(&Type::INT4_ARRAY), "integer[]");
    assert_eq!(type_name(&Type::TIMESTAMPTZ), "timestamp with time zone");
    assert_eq!(type_name(&Type::TEXT), "text");
    assert!(is_bounded(&Type::INT8) && !is_bounded(&Type::TEXT));
}

/// The text of one level of a record holding one text field, as PostgreSQL writes it.
fn reference_nested(depth: usize, leaf: &str) -> String {
    let mut text = leaf.to_owned();
    for _ in 0..depth {
        let escaped = text.replace('\\', "\\\\").replace('"', "\"\"");
        text = format!("(\"{escaped}\")");
    }
    text
}

fn nested_record(depth: usize, leaf: &[u8]) -> Vec<u8> {
    let mut raw = leaf.to_vec();
    let mut oid = Type::TEXT.oid();
    for _ in 0..depth {
        let mut next = 1_i32.to_be_bytes().to_vec();
        next.extend_from_slice(&oid.to_be_bytes());
        next.extend_from_slice(&(raw.len() as i32).to_be_bytes());
        next.extend_from_slice(&raw);
        raw = next;
        oid = Type::RECORD.oid();
    }
    raw
}

#[test]
fn nested_records_match_postgres_and_report_their_full_size() {
    let leaf = "a\"b\\c, d";
    for depth in 1..=6 {
        let raw = nested_record(depth, leaf.as_bytes());
        let expected = reference_nested(depth, leaf);
        let Decoded::Cell(Cell::Text {
            v,
            truncated,
            bytes,
        }) = decode(&Type::RECORD, Some(&raw), usize::MAX)
        else {
            panic!("text expected");
        };
        assert_eq!(
            (v, truncated, bytes),
            (expected.clone(), false, expected.len() as u64)
        );
        // A preview cuts the same text short and still reports the whole size.
        let Decoded::Cell(Cell::Text {
            v,
            truncated,
            bytes,
        }) = decode(&Type::RECORD, Some(&raw), 9)
        else {
            panic!("text expected");
        };
        assert!(truncated && bytes == expected.len() as u64, "{depth}");
        assert!(expected.starts_with(&v) && v.len() <= 9, "{depth}: {v}");
    }
}

#[test]
fn escaping_at_every_level_does_not_multiply_what_is_held() {
    let depth = limits::MAX_NESTING - 1;
    let leaf = "\"\\".repeat(2_000);
    let raw = nested_record(depth, leaf.as_bytes());
    let meter = std::rc::Rc::new(Meter::default());
    let preview = 256;
    let Decoded::Cell(Cell::Text {
        v,
        truncated,
        bytes,
    }) = decode_metered(&Type::RECORD, Some(&raw), preview, &meter)
    else {
        panic!("text expected");
    };
    assert!(truncated && v.len() <= preview);
    // Unbounded, the leaf alone would grow about 3 times per level, to many megabytes. Here the
    // buffers hold a preview per level and the leaf once.
    let reference = reference_nested(depth, &leaf).len();
    assert_eq!(bytes as usize, reference, "the reported size stays exact");
    let bound = (depth + 2) * preview + 2 * leaf.len() + 4_096;
    assert!(
        meter.peak() <= bound,
        "held {} bytes, bound {bound}, full text {reference}",
        meter.peak()
    );
    assert!(
        reference > 50 * bound,
        "the test is only meaningful when the full text is large"
    );
}

#[test]
fn nesting_beyond_the_limit_goes_to_the_server() {
    let raw = nested_record(limits::MAX_NESTING + 2, b"x");
    assert_eq!(decode(&Type::RECORD, Some(&raw), 100), Decoded::ServerText);
}

#[test]
fn an_array_with_an_empty_dimension_is_refused_instead_of_walked() {
    let int4 = Type::INT4.oid();
    let raw = array(int4, &[(i32::MAX, 1), (0, 1)], &[]);
    assert_eq!(
        decode(&Type::INT4_ARRAY, Some(&raw), 64),
        Decoded::ServerText
    );
    let raw = array(int4, &[(0, 1)], &[]);
    assert_eq!(
        decode(&Type::INT4_ARRAY, Some(&raw), 64),
        Decoded::ServerText
    );
}

#[test]
fn a_number_longer_than_the_preview_is_cut_and_reports_its_full_size() {
    // 10^131071, which is ten bytes on the wire.
    let huge = numeric_bytes(32_767, 0, 0, &[1000]);
    let full = 131_072;
    let Decoded::Cell(Cell::Text {
        v,
        truncated,
        bytes,
    }) = decode(&Type::NUMERIC, Some(&huge), 16)
    else {
        panic!("not text");
    };
    assert_eq!(
        (v.as_str(), truncated, bytes),
        ("1000000000000000", true, full)
    );

    // The end of a long fraction is cut the same way, and the sign counts.
    let long = numeric_bytes(0, 0x4000, 16_000, &[7, 5000]);
    let Decoded::Cell(Cell::Text { v, bytes, .. }) = decode(&Type::NUMERIC, Some(&long), 6) else {
        panic!("not text");
    };
    assert_eq!((v.as_str(), bytes), ("-7.500", 16_003));

    // One that fits stays a number, down to the last byte.
    let fits = numeric_bytes(1, 0x4000, 2, &[1, 2345, 6700]);
    assert_eq!(
        decode(&Type::NUMERIC, Some(&fits), 9),
        Decoded::Cell(Cell::Decimal {
            v: "-12345.67".into()
        })
    );
    assert!(matches!(
        decode(&Type::NUMERIC, Some(&fits), 8),
        Decoded::Cell(Cell::Text { bytes: 9, .. })
    ));
}

#[test]
fn numbers_in_a_container_hold_no_more_than_the_preview() {
    let huge = numeric_bytes(32_767, 0, 0, &[1000]);
    let items = vec![Some(huge.as_slice()); 50];
    let raw = array(Type::NUMERIC.oid(), &[(50, 1)], &items);
    let meter = std::rc::Rc::<Meter>::default();
    let decoded = decode_metered(&Type::NUMERIC_ARRAY, Some(&raw), 64, &meter);
    let Decoded::Cell(Cell::Text {
        v,
        truncated,
        bytes,
    }) = decoded
    else {
        panic!("not text");
    };
    assert!(v.starts_with("{1000") && v.len() == 64 && truncated);
    // Fifty numbers, the commas between them and the braces.
    assert_eq!(bytes, 50 * 131_072 + 49 + 2);
    assert!(meter.peak() <= 64 * 4, "{} bytes held", meter.peak());
}
