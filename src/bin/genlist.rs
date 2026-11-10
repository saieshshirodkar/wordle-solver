use std::collections::BTreeSet;
use std::process::ExitCode;

use wordle_solver::types::WORD_LEN;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: genlist <dictionary>... <output>");
        return ExitCode::from(2);
    }
    let (sources, output) = args.split_at(args.len() - 1);
    let output = &output[0];

    let mut words: BTreeSet<[u8; WORD_LEN]> = BTreeSet::new();
    let mut scanned = 0u64;
    let mut wrong_case = 0u64;
    let mut wrong_len = 0u64;

    for path in sources {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("cannot read {path}: {e}");
                return ExitCode::FAILURE;
            }
        };

        let mut here = 0u64;
        for raw in text.as_bytes().split(|&b| b == b'\n') {
            let line = raw.strip_suffix(b"\r").unwrap_or(raw);
            if line.is_empty() {
                continue;
            }
            here += 1;

            if line.len() != WORD_LEN {
                wrong_len += 1;
                continue;
            }
            let Ok(bytes) = <[u8; WORD_LEN]>::try_from(line) else {
                wrong_case += 1;
                continue;
            };
            if wordle_solver::encode::try_encode(std::str::from_utf8(&bytes).unwrap_or_default())
                .is_none()
            {
                wrong_case += 1;
                continue;
            }
            words.insert(bytes);
        }
        scanned += here;
        eprintln!("{path}: {here} lines");
    }

    if words.is_empty() {
        eprintln!("no {WORD_LEN}-letter words found");
        return ExitCode::FAILURE;
    }

    let mut body = String::with_capacity(words.len() * (WORD_LEN + 1));
    for w in &words {
        body.push_str(std::str::from_utf8(w).unwrap_or_default());
        body.push('\n');
    }
    if let Err(e) = std::fs::write(output, body) {
        eprintln!("cannot write {output}: {e}");
        return ExitCode::FAILURE;
    }

    eprintln!(
        "{scanned} lines across {} dictionaries, {} usable, {wrong_len} wrong length, {wrong_case} non a-z",
        sources.len(),
        words.len()
    );
    eprintln!("wrote {output}");
    ExitCode::SUCCESS
}
