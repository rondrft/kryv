//! Reads, from a built 64-bit Windows program, what Windows uses before the program starts.

/// The bytes of a program.
pub struct Image(Vec<u8>);

impl Image {
    pub fn read(path: &str) -> Self {
        Self(std::fs::read(path).unwrap())
    }

    /// The flags that Windows applies when it resolves the imports, from the load configuration.
    pub fn dependent_load_flags(&self) -> u16 {
        // The load configuration is entry 10 of the data directories.
        let config = self.offset(self.u32_at(self.optional_header() + 112 + 10 * 8));
        self.u16_at(config + 78)
    }

    /// The DLLs that Windows loads before the program starts, in lowercase.
    pub fn imported_dlls(&self) -> Vec<String> {
        // The import table is entry 1 of the data directories, a list of 20-byte descriptors.
        let table = self.offset(self.u32_at(self.optional_header() + 112 + 8));
        (table..)
            .step_by(20)
            .map(|descriptor| self.u32_at(descriptor + 12))
            .take_while(|&name| name != 0)
            .map(|name| {
                let start = self.offset(name);
                let end = start + self.0[start..].iter().position(|&b| b == 0).unwrap();
                String::from_utf8_lossy(&self.0[start..end]).to_lowercase()
            })
            .collect()
    }

    /// Whether its properties have this value, as Windows shows them.
    pub fn has_property(&self, name: &str, value: &str) -> bool {
        let wide = |text: &str| -> Vec<u8> {
            text.encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes)
                .collect()
        };
        let (name, value) = (wide(name), wide(value));
        // The value comes right after the name, aligned to 4 bytes.
        self.0
            .windows(name.len())
            .enumerate()
            .filter(|(_, bytes)| *bytes == name)
            .any(|(at, _)| {
                let after = &self.0[at + name.len()..];
                after.starts_with(&value) || after[2..].starts_with(&value)
            })
    }

    fn optional_header(&self) -> usize {
        self.u32_at(0x3c) as usize + 24
    }

    /// Converts an address in the loaded program into a position in the file.
    fn offset(&self, rva: u32) -> usize {
        let pe = self.u32_at(0x3c) as usize;
        let first = pe + 24 + usize::from(self.u16_at(pe + 20));
        (0..usize::from(self.u16_at(pe + 6)))
            .map(|index| first + index * 40)
            .find_map(|section| {
                let start = self.u32_at(section + 12);
                let size = self.u32_at(section + 16);
                (start..start + size)
                    .contains(&rva)
                    .then(|| (rva - start + self.u32_at(section + 20)) as usize)
            })
            .unwrap()
    }

    fn u16_at(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.0[at], self.0[at + 1]])
    }

    fn u32_at(&self, at: usize) -> u32 {
        u32::from_le_bytes(self.0[at..at + 4].try_into().unwrap())
    }
}

/// Whether a DLL belongs to a C or C++ runtime that the user would have to install.
pub fn is_c_runtime(dll: &str) -> bool {
    ["vcruntime", "msvcp", "ucrtbase", "api-ms-win-crt-"]
        .iter()
        .any(|prefix| dll.starts_with(prefix))
}
