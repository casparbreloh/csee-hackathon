use std::collections::VecDeque;

#[derive(Debug, Default)]
pub(super) struct Partial {
    pub(super) text: String,
    pub(super) ready: VecDeque<String>,
    pub(super) closed: bool,
    scanned: usize,
    nesting: Vec<u8>,
    quoted: bool,
    escaped: bool,
    start: Option<usize>,
}

const STEPS: [u8; 2] = [b'{', b'['];

impl Partial {
    pub(super) fn push(&mut self, chunk: &str) {
        self.text.push_str(chunk);
        for index in self.scanned..self.text.len() {
            let byte = self.text.as_bytes()[index];
            if self.quoted {
                match (self.escaped, byte) {
                    (true, _) => self.escaped = false,
                    (false, b'\\') => self.escaped = true,
                    (false, b'"') => self.quoted = false,
                    _ => {}
                }
                continue;
            }
            match byte {
                b'"' => self.quoted = true,
                b'{' | b'[' => {
                    if byte == b'{' && self.nesting == STEPS {
                        self.start = Some(index);
                    }
                    self.nesting.push(byte);
                }
                b'}' | b']' => {
                    self.nesting.pop();
                    match (byte, self.nesting.as_slice()) {
                        (b'}', nesting) if nesting == STEPS => {
                            if let Some(start) = self.start.take() {
                                self.ready.push_back(self.text[start..=index].to_owned());
                            }
                        }
                        (b']', [b'{']) => self.closed = true,
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        self.scanned = self.text.len();
    }
}
