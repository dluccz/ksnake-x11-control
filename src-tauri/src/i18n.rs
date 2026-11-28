use crate::smart_sync::SmartSyncHealth;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Locale {
    Pt,
    En,
}

impl Locale {
    pub fn as_str(&self) -> &'static str {
        match self {
            Locale::Pt => "pt",
            Locale::En => "en",
        }
    }

    pub fn from_str(s: &str) -> Self {
        if s.eq_ignore_ascii_case("en") {
            Locale::En
        } else {
            Locale::Pt
        }
    }
}

pub fn translate_action_name(locale: Locale, raw_name: &str) -> String {
    match locale {
        Locale::Pt => match raw_name {
            "Parar Midia" => "Parar Mídia",
            "Proxima Faixa" => "Próxima Faixa",
            "Multimidia" => "Reprodutor de Mídia",
            "Pagina Inicial" => "Página Inicial",
            "Atualizar Pagina" => "Atualizar Página",
            "Avancar Pagina" => "Avançar Página",
            "Voltar Pagina" => "Voltar Página",
            "Left Button" => "Botão Esquerdo",
            "Right Button" => "Botão Direito",
            "Middle Button" => "Botão do Meio",
            "Back" => "Voltar",
            "Forward" => "Avançar",
            "DPI Loop" => "Ciclo de DPI",
            other => other,
        }
        .to_string(),
        Locale::En => match raw_name {
            "Botão Esquerdo" | "Left Button" => "Left Click",
            "Botão Direito" | "Right Button" => "Right Click",
            "Botão do Meio" | "Middle Button" => "Middle Click",
            "Voltar" | "Back" => "Back",
            "Avançar" | "Forward" => "Forward",
            "Scroll para Cima" => "Scroll Up",
            "Scroll para Baixo" => "Scroll Down",
            "Ciclo de DPI" | "DPI Loop" => "DPI Cycle",
            "Desativado" => "Disabled",
            "Mudo" => "Mute",
            "Parar Midia" | "Parar Mídia" => "Stop Media",
            "Faixa Anterior" => "Previous Track",
            "Proxima Faixa" | "Próxima Faixa" => "Next Track",
            "Multimidia" | "Multimídia" => "Media Player",
            "Pagina Inicial" | "Página Inicial" => "Home Page",
            "Atualizar Pagina" | "Atualizar Página" => "Refresh Page",
            "Parar Carregamento" => "Stop Loading",
            "Avancar Pagina" | "Avançar Página" => "Browser Forward",
            "Voltar Pagina" | "Voltar Página" => "Browser Back",
            "Favoritos" => "Bookmarks",
            "Pesquisar" => "Search",
            "Calculadora" => "Calculator",
            "Meu Computador" => "My Computer",
            "E-mail" => "Mail",
            other => other,
        }
        .to_string(),
    }
}

pub fn short_btn_label(locale: Locale, index: usize) -> &'static str {
    let pt = [
        "Clique Esquerdo",
        "Clique Direito",
        "Botão do Meio",
        "Lateral Voltar",
        "Lateral Avançar",
        "Ciclo de DPI",
    ];
    let en = [
        "Left Click",
        "Right Click",
        "Middle Click",
        "Side Back",
        "Side Forward",
        "DPI Cycle",
    ];
    match locale {
        Locale::Pt => pt.get(index).copied().unwrap_or(""),
        Locale::En => en.get(index).copied().unwrap_or(""),
    }
}

pub fn light_mode_label(locale: Locale, mode: u8) -> &'static str {
    match (locale, mode) {
        (Locale::Pt, 0) => "Desligado",
        (Locale::Pt, 1) => "Onda",
        (Locale::Pt, 2) => "Neon",
        (Locale::Pt, 3) => "Flash Cíclico",
        (Locale::Pt, 4) => "YOYO Ball",
        (Locale::Pt, 5) => "Flash Único",
        (Locale::Pt, 6) => "Respiração",
        (Locale::En, 0) => "Off",
        (Locale::En, 1) => "Wave",
        (Locale::En, 2) => "Neon",
        (Locale::En, 3) => "Cyclic Flash",
        (Locale::En, 4) => "YOYO Ball",
        (Locale::En, 5) => "Single Flash",
        (Locale::En, 6) => "Breathing",
        _ => "Neon",
    }
}

pub fn smart_health_label(locale: Locale, health: SmartSyncHealth) -> &'static str {
    match (locale, health) {
        (Locale::Pt, SmartSyncHealth::Synced) => "Sincronizado",
        (Locale::Pt, SmartSyncHealth::RestoredFromCache) => "Restaurado automaticamente",
        (Locale::Pt, SmartSyncHealth::WaitingForDevice) => "Aguardando mouse",
        (Locale::Pt, SmartSyncHealth::PendingSync) => "Pendente (offline)",
        (Locale::Pt, SmartSyncHealth::Disabled) => "Desativado",
        (Locale::Pt, SmartSyncHealth::SimulationPaused) => "Pausado (Simulação)",
        (Locale::Pt, SmartSyncHealth::Uninitialized) => "Sem cache ainda",
        (Locale::En, SmartSyncHealth::Synced) => "Synced",
        (Locale::En, SmartSyncHealth::RestoredFromCache) => "Auto-restored",
        (Locale::En, SmartSyncHealth::WaitingForDevice) => "Waiting for mouse",
        (Locale::En, SmartSyncHealth::PendingSync) => "Pending sync",
        (Locale::En, SmartSyncHealth::Disabled) => "Disabled",
        (Locale::En, SmartSyncHealth::SimulationPaused) => "Paused (Simulation)",
        (Locale::En, SmartSyncHealth::Uninitialized) => "Not cached yet",
    }
}

pub fn format_drift_fields(locale: Locale, fields: &[String]) -> String {
    fields
        .iter()
        .map(|f| match (locale, f.as_str()) {
            (Locale::Pt, "dpi") => "DPI",
            (Locale::Pt, "report_rate") => "Polling Rate",
            (Locale::Pt, "lod") => "LOD",
            (Locale::Pt, "sensor") => "Sensor",
            (Locale::Pt, "debounce") => "Debounce",
            (Locale::Pt, "scroll") => "Scroll",
            (Locale::Pt, "sleep") => "Suspensão",
            (Locale::Pt, "rgb") => "RGB",
            (Locale::Pt, "highspeed") => "Modo Turbo",
            (Locale::Pt, "buttons") => "Botões",
            (Locale::En, "dpi") => "DPI",
            (Locale::En, "report_rate") => "Polling Rate",
            (Locale::En, "lod") => "LOD",
            (Locale::En, "sensor") => "Sensor",
            (Locale::En, "debounce") => "Debounce",
            (Locale::En, "scroll") => "Scroll",
            (Locale::En, "sleep") => "Sleep Timer",
            (Locale::En, "rgb") => "RGB",
            (Locale::En, "highspeed") => "High-Speed",
            (Locale::En, "buttons") => "Buttons",
            (_, other) => other,
        })
        .collect::<Vec<_>>()
        .join(", ")
}
