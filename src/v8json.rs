const CONTEXT: usize = 10;

struct Parser {
    units: Vec<u16>,
    pos: usize,
}

type Fail = String;

#[derive(PartialEq, Clone, Copy)]
enum Tok {
    Eos,
    Number,
    Str,
    Other,
}

pub fn message(text: &str, _error: &serde_json::Error) -> String {
    let mut p = Parser {
        units: text.encode_utf16().collect(),
        pos: 0,
    };
    match p.document() {
        Err(m) => m,
        Ok(()) => "Unexpected end of JSON input".into(),
    }
}

impl Parser {
    fn peek(&self) -> Option<u16> {
        self.units.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(0x20 | 0x09 | 0x0a | 0x0d)) {
            self.pos += 1;
        }
    }

    fn location(&self, pos: usize) -> String {
        let mut line = 1;
        let mut col = 1;
        let mut i = 0;
        while i < pos.min(self.units.len()) {
            match self.units[i] {
                0x0a => {
                    line += 1;
                    col = 1;
                }
                0x0d => {
                    if self.units.get(i + 1) == Some(&0x0a) && i + 1 < pos {
                        i += 1;
                    }
                    line += 1;
                    col = 1;
                }
                _ => col += 1,
            }
            i += 1;
        }
        format!("position {pos} (line {line} column {col})")
    }

    fn with_position(&self, what: &str, pos: usize) -> Fail {
        format!("{what} in JSON at {}", self.location(pos))
    }

    fn tok_at(&self, pos: usize) -> Tok {
        match self.units.get(pos) {
            None => Tok::Eos,
            Some(0x22) => Tok::Str,
            Some(0x2d) | Some(0x30..=0x39) => Tok::Number,
            Some(_) => Tok::Other,
        }
    }

    fn unexpected(&self, pos: usize) -> Fail {
        match self.tok_at(pos) {
            Tok::Eos => "Unexpected end of JSON input".into(),
            Tok::Number => self.with_position("Unexpected number", pos),
            Tok::Str => self.with_position("Unexpected string", pos),
            Tok::Other => {
                let source = String::from_utf16_lossy(&self.units);
                if matches!(source.as_str(), "NaN" | "Infinity" | "undefined") {
                    return format!("\"{source}\" is not valid JSON");
                }
                let ch = String::from_utf16_lossy(&self.units[pos..pos + 1]);
                let len = self.units.len();
                if len > CONTEXT * 2 {
                    if pos < CONTEXT {
                        let ctx = String::from_utf16_lossy(&self.units[0..pos + CONTEXT]);
                        format!("Unexpected token '{ch}', \"{ctx}\"... is not valid JSON")
                    } else if pos < len - CONTEXT {
                        let ctx =
                            String::from_utf16_lossy(&self.units[pos - CONTEXT..pos + CONTEXT]);
                        format!("Unexpected token '{ch}', ...\"{ctx}\"... is not valid JSON")
                    } else {
                        let ctx = String::from_utf16_lossy(&self.units[pos - CONTEXT..]);
                        format!("Unexpected token '{ch}', ...\"{ctx}\" is not valid JSON")
                    }
                } else {
                    format!("Unexpected token '{ch}', \"{source}\" is not valid JSON")
                }
            }
        }
    }

    fn expected(&self, what: &str) -> Fail {
        self.with_position(what, self.pos)
    }

    fn document(&mut self) -> Result<(), Fail> {
        self.skip_ws();
        self.value()?;
        self.skip_ws();
        if self.pos < self.units.len() {
            return Err(
                self.with_position("Unexpected non-whitespace character after JSON", self.pos)
            );
        }
        Ok(())
    }

    fn literal(&mut self, word: &str) -> Result<(), Fail> {
        for expected in word.encode_utf16() {
            match self.peek() {
                Some(c) if c == expected => self.pos += 1,
                _ => return Err(self.unexpected(self.pos)),
            }
        }
        Ok(())
    }

    fn value(&mut self) -> Result<(), Fail> {
        match self.peek() {
            None => Err("Unexpected end of JSON input".into()),
            Some(0x22) => self.string(),
            Some(0x7b) => self.object(),
            Some(0x5b) => self.array(),
            Some(0x74) => self.literal("true"),
            Some(0x66) => self.literal("false"),
            Some(0x6e) => self.literal("null"),
            Some(0x2d) | Some(0x30..=0x39) => self.number(),
            Some(_) => Err(self.unexpected(self.pos)),
        }
    }

    fn string(&mut self) -> Result<(), Fail> {
        self.pos += 1;
        loop {
            match self.peek() {
                None => {
                    return Err(self.with_position("Unterminated string", self.pos));
                }
                Some(0x22) => {
                    self.pos += 1;
                    return Ok(());
                }
                Some(c) if c < 0x20 => {
                    return Err(
                        self.with_position("Bad control character in string literal", self.pos)
                    );
                }
                Some(0x5c) => {
                    self.pos += 1;
                    match self.peek() {
                        None => return Err(self.with_position("Unterminated string", self.pos)),
                        Some(0x22 | 0x5c | 0x2f | 0x62 | 0x66 | 0x6e | 0x72 | 0x74) => {
                            self.pos += 1
                        }
                        Some(0x75) => {
                            self.pos += 1;
                            for _ in 0..4 {
                                match self.peek() {
                                    Some(c)
                                        if (c as u8 as u16 == c)
                                            && (c as u8).is_ascii_hexdigit() =>
                                    {
                                        self.pos += 1
                                    }
                                    None => {
                                        return Err(
                                            self.with_position("Bad Unicode escape", self.pos)
                                        )
                                    }
                                    Some(_) => {
                                        return Err(
                                            self.with_position("Bad Unicode escape", self.pos)
                                        )
                                    }
                                }
                            }
                        }
                        Some(_) => {
                            return Err(self.with_position("Bad escaped character", self.pos))
                        }
                    }
                }
                Some(_) => self.pos += 1,
            }
        }
    }

    fn digits(&mut self) -> usize {
        let start = self.pos;
        while matches!(self.peek(), Some(0x30..=0x39)) {
            self.pos += 1;
        }
        self.pos - start
    }

    fn number(&mut self) -> Result<(), Fail> {
        if self.peek() == Some(0x2d) {
            self.pos += 1;
            if !matches!(self.peek(), Some(0x30..=0x39)) {
                return Err(self.with_position("No number after minus sign", self.pos));
            }
        }
        if self.peek() == Some(0x30) {
            self.pos += 1;
            if matches!(self.peek(), Some(0x30..=0x39)) {
                return Err(self.unexpected(self.pos));
            }
        } else {
            self.digits();
        }
        if self.peek() == Some(0x2e) {
            self.pos += 1;
            if self.digits() == 0 {
                return Err(self.with_position("Unterminated fractional number", self.pos));
            }
        }
        if matches!(self.peek(), Some(0x65 | 0x45)) {
            self.pos += 1;
            if matches!(self.peek(), Some(0x2b | 0x2d)) {
                self.pos += 1;
            }
            if self.digits() == 0 {
                return Err(self.with_position("Exponent part is missing a number", self.pos));
            }
        }
        Ok(())
    }

    fn object(&mut self) -> Result<(), Fail> {
        self.pos += 1;
        self.skip_ws();
        if self.peek() == Some(0x7d) {
            self.pos += 1;
            return Ok(());
        }
        let mut first = true;
        loop {
            if self.peek() != Some(0x22) {
                return Err(self.expected(if first {
                    "Expected property name or '}'"
                } else {
                    "Expected double-quoted property name"
                }));
            }
            self.string()?;
            self.skip_ws();
            if self.peek() != Some(0x3a) {
                return Err(self.expected("Expected ':' after property name"));
            }
            self.pos += 1;
            self.skip_ws();
            self.value()?;
            self.skip_ws();
            match self.peek() {
                Some(0x2c) => {
                    self.pos += 1;
                    self.skip_ws();
                    first = false;
                }
                Some(0x7d) => {
                    self.pos += 1;
                    return Ok(());
                }
                _ => return Err(self.expected("Expected ',' or '}' after property value")),
            }
        }
    }

    fn array(&mut self) -> Result<(), Fail> {
        self.pos += 1;
        self.skip_ws();
        if self.peek() == Some(0x5d) {
            self.pos += 1;
            return Ok(());
        }
        loop {
            self.value()?;
            self.skip_ws();
            match self.peek() {
                Some(0x2c) => {
                    self.pos += 1;
                    self.skip_ws();
                }
                Some(0x5d) => {
                    self.pos += 1;
                    return Ok(());
                }
                _ => return Err(self.expected("Expected ',' or ']' after array element")),
            }
        }
    }
}
