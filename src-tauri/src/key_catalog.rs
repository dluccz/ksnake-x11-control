#[derive(Debug, Clone, Copy)]
pub struct PredefinedKeyAction {
    pub name: &'static str,
    pub r#type: u8,
    pub code1: u8,
    pub code2: u8,
    pub code3: u8,
}

#[derive(Debug, Clone, Copy)]
pub struct HidKeyOption {
    pub label: &'static str,
    pub hid_code: u8,
}

pub const REPORT_RATE_HZ: [u16; 4] = [125, 250, 500, 1000];
pub const SLEEP_TIME_VALUES: [u8; 7] = [1, 3, 5, 10, 20, 30, 60];

pub const MOUSE_ACTIONS: &[PredefinedKeyAction] = &[
    PredefinedKeyAction { name: "Botão Esquerdo", r#type: 32, code1: 1, code2: 0, code3: 0 },
    PredefinedKeyAction { name: "Botão Direito", r#type: 32, code1: 2, code2: 0, code3: 0 },
    PredefinedKeyAction { name: "Botão do Meio", r#type: 32, code1: 4, code2: 0, code3: 0 },
    PredefinedKeyAction { name: "Voltar", r#type: 32, code1: 8, code2: 0, code3: 0 },
    PredefinedKeyAction { name: "Avançar", r#type: 32, code1: 16, code2: 0, code3: 0 },
    PredefinedKeyAction { name: "Scroll para Cima", r#type: 33, code1: 56, code2: 1, code3: 0 },
    PredefinedKeyAction { name: "Scroll para Baixo", r#type: 33, code1: 56, code2: 255, code3: 0 },
    PredefinedKeyAction { name: "Ciclo de DPI", r#type: 33, code1: 85, code2: 0, code3: 0 },
    PredefinedKeyAction { name: "Desativado", r#type: 32, code1: 0, code2: 0, code3: 0 },
];

pub const MEDIA_ACTIONS: &[PredefinedKeyAction] = &[
    PredefinedKeyAction { name: "Volume +", r#type: 48, code1: 233, code2: 0, code3: 0 },
    PredefinedKeyAction { name: "Volume -", r#type: 48, code1: 234, code2: 0, code3: 0 },
    PredefinedKeyAction { name: "Mudo", r#type: 48, code1: 226, code2: 0, code3: 0 },
    PredefinedKeyAction { name: "Play/Pause", r#type: 48, code1: 205, code2: 0, code3: 0 },
    PredefinedKeyAction { name: "Parar Midia", r#type: 48, code1: 183, code2: 0, code3: 0 },
    PredefinedKeyAction { name: "Faixa Anterior", r#type: 48, code1: 182, code2: 0, code3: 0 },
    PredefinedKeyAction { name: "Proxima Faixa", r#type: 48, code1: 181, code2: 0, code3: 0 },
    PredefinedKeyAction { name: "Multimidia", r#type: 48, code1: 131, code2: 1, code3: 0 },
    PredefinedKeyAction { name: "Pagina Inicial", r#type: 48, code1: 35, code2: 2, code3: 0 },
    PredefinedKeyAction { name: "Atualizar Pagina", r#type: 48, code1: 39, code2: 2, code3: 0 },
    PredefinedKeyAction { name: "Parar Carregamento", r#type: 48, code1: 38, code2: 2, code3: 0 },
    PredefinedKeyAction { name: "Avancar Pagina", r#type: 48, code1: 37, code2: 2, code3: 0 },
    PredefinedKeyAction { name: "Voltar Pagina", r#type: 48, code1: 36, code2: 2, code3: 0 },
    PredefinedKeyAction { name: "Favoritos", r#type: 48, code1: 42, code2: 2, code3: 0 },
    PredefinedKeyAction { name: "Pesquisar", r#type: 48, code1: 33, code2: 2, code3: 0 },
    PredefinedKeyAction { name: "Calculadora", r#type: 48, code1: 146, code2: 1, code3: 0 },
    PredefinedKeyAction { name: "Meu Computador", r#type: 48, code1: 148, code2: 1, code3: 0 },
    PredefinedKeyAction { name: "E-mail", r#type: 48, code1: 138, code2: 1, code3: 0 },
];

pub const KEYBOARD_HID_KEYS: &[HidKeyOption] = &[
    HidKeyOption { label: "A", hid_code: 4 },
    HidKeyOption { label: "B", hid_code: 5 },
    HidKeyOption { label: "C", hid_code: 6 },
    HidKeyOption { label: "D", hid_code: 7 },
    HidKeyOption { label: "E", hid_code: 8 },
    HidKeyOption { label: "F", hid_code: 9 },
    HidKeyOption { label: "G", hid_code: 10 },
    HidKeyOption { label: "H", hid_code: 11 },
    HidKeyOption { label: "I", hid_code: 12 },
    HidKeyOption { label: "J", hid_code: 13 },
    HidKeyOption { label: "K", hid_code: 14 },
    HidKeyOption { label: "L", hid_code: 15 },
    HidKeyOption { label: "M", hid_code: 16 },
    HidKeyOption { label: "N", hid_code: 17 },
    HidKeyOption { label: "O", hid_code: 18 },
    HidKeyOption { label: "P", hid_code: 19 },
    HidKeyOption { label: "Q", hid_code: 20 },
    HidKeyOption { label: "R", hid_code: 21 },
    HidKeyOption { label: "S", hid_code: 22 },
    HidKeyOption { label: "T", hid_code: 23 },
    HidKeyOption { label: "U", hid_code: 24 },
    HidKeyOption { label: "V", hid_code: 25 },
    HidKeyOption { label: "W", hid_code: 26 },
    HidKeyOption { label: "X", hid_code: 27 },
    HidKeyOption { label: "Y", hid_code: 28 },
    HidKeyOption { label: "Z", hid_code: 29 },
    HidKeyOption { label: "1", hid_code: 30 },
    HidKeyOption { label: "2", hid_code: 31 },
    HidKeyOption { label: "3", hid_code: 32 },
    HidKeyOption { label: "4", hid_code: 33 },
    HidKeyOption { label: "5", hid_code: 34 },
    HidKeyOption { label: "6", hid_code: 35 },
    HidKeyOption { label: "7", hid_code: 36 },
    HidKeyOption { label: "8", hid_code: 37 },
    HidKeyOption { label: "9", hid_code: 38 },
    HidKeyOption { label: "0", hid_code: 39 },
    HidKeyOption { label: "Enter", hid_code: 40 },
    HidKeyOption { label: "Esc", hid_code: 41 },
    HidKeyOption { label: "Backspace", hid_code: 42 },
    HidKeyOption { label: "Tab", hid_code: 43 },
    HidKeyOption { label: "Espaço", hid_code: 44 },
    HidKeyOption { label: "CapsLock", hid_code: 57 },
    HidKeyOption { label: "F1", hid_code: 58 },
    HidKeyOption { label: "F2", hid_code: 59 },
    HidKeyOption { label: "F3", hid_code: 60 },
    HidKeyOption { label: "F4", hid_code: 61 },
    HidKeyOption { label: "F5", hid_code: 62 },
    HidKeyOption { label: "F6", hid_code: 63 },
    HidKeyOption { label: "F7", hid_code: 64 },
    HidKeyOption { label: "F8", hid_code: 65 },
    HidKeyOption { label: "F9", hid_code: 66 },
    HidKeyOption { label: "F10", hid_code: 67 },
    HidKeyOption { label: "F11", hid_code: 68 },
    HidKeyOption { label: "F12", hid_code: 69 },
    HidKeyOption { label: "PrintScreen", hid_code: 70 },
    HidKeyOption { label: "Insert", hid_code: 73 },
    HidKeyOption { label: "Home", hid_code: 74 },
    HidKeyOption { label: "PageUp", hid_code: 75 },
    HidKeyOption { label: "Delete", hid_code: 76 },
    HidKeyOption { label: "End", hid_code: 77 },
    HidKeyOption { label: "PageDown", hid_code: 78 },
    HidKeyOption { label: "Seta Direita", hid_code: 79 },
    HidKeyOption { label: "Seta Esquerda", hid_code: 80 },
    HidKeyOption { label: "Seta Baixo", hid_code: 81 },
    HidKeyOption { label: "Seta Cima", hid_code: 82 },
];

pub fn slint_key_text_to_hid(text: &str) -> Option<u8> {
    let mut chars = text.chars();
    let ch = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    match ch {
        'a'..='z' => Some(4 + (ch as u8 - b'a')),
        'A'..='Z' => Some(4 + (ch as u8 - b'A')),
        '1'..='9' => Some(30 + (ch as u8 - b'1')),
        '0' => Some(39),
        '\n' | '\r' => Some(40),
        '\u{001b}' => Some(41),
        '\u{0008}' => Some(42),
        '\t' => Some(43),
        ' ' => Some(44),
        '\u{007f}' => Some(76),
        // Slint private-use special keys (Slint Key enum values)
        '\u{f700}' => Some(82), // UpArrow
        '\u{f701}' => Some(81), // DownArrow
        '\u{f702}' => Some(80), // LeftArrow
        '\u{f703}' => Some(79), // RightArrow
        '\u{f704}' => Some(58), // F1
        '\u{f705}' => Some(59), // F2
        '\u{f706}' => Some(60), // F3
        '\u{f707}' => Some(61), // F4
        '\u{f708}' => Some(62), // F5
        '\u{f709}' => Some(63), // F6
        '\u{f70a}' => Some(64), // F7
        '\u{f70b}' => Some(65), // F8
        '\u{f70c}' => Some(66), // F9
        '\u{f70d}' => Some(67), // F10
        '\u{f70e}' => Some(68), // F11
        '\u{f70f}' => Some(69), // F12
        '\u{f727}' => Some(73), // Insert
        '\u{f728}' => Some(76), // Delete
        '\u{f729}' => Some(74), // Home
        '\u{f72b}' => Some(77), // End
        '\u{f72c}' => Some(75), // PageUp
        '\u{f72d}' => Some(78), // PageDown
        _ => None,
    }
}

pub fn hid_code_to_keyboard_index(hid_code: u8) -> usize {
    KEYBOARD_HID_KEYS
        .iter()
        .position(|k| k.hid_code == hid_code)
        .unwrap_or(0)
}
