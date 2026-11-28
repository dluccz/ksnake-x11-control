# K-Snake X11 Control Center (Mouse Hub)

Software desktop 100% nativo para Windows construído em **Rust (`Slint` + `hidapi`)** — sem Edge WebView2, sem navegador embutido e sem processos de runtime web — para controle completo do mouse gamer **K-Snake X11** (USB e Wireless 2.4G).

Desenvolvido por **[dluccz](https://github.com/dluccz)** — [dluc.cz](https://dluc.cz/)

---

## Recursos

- **100% Nativo em Rust + Slint (Zero WebView2)**:
  - Binário único portátil sem dependência de Edge WebView2 ou servidor `localhost`.
  - Baixíssimo consumo de RAM e inicialização instantânea.
- **Comunicação Direta USB / 2.4G HID sem Interferência**:
  - Suporte nativo aos receptores `VID 0xA8A4` (USB) e `VID 0xA8A5` (2.4G) / `PID 0x2255` (`UsagePage 0xFF01`, `Usage 0x0010`).
  - Monitoramento 100% passivo durante uso ativo/jogos (zero escritas HID periódicas em segundo plano, evitando interferências no RF 2.4G).
  - Atualização otimista em tempo real (0ms de travamento na interface).
- **Alerta Nativo de Bateria Fraca no Windows**:
  - Dispara notificação nativa do sistema operacional quando a bateria cai para `<= 20%` (Bateria Fraca) e `<= 10%` (Bateria Crítica), com histerese e rearme automático ao carregar.
- **Desempenho e Sensor**:
  - 6 estágios de sensibilidade independentes (`200 DPI` a `12.000 DPI` em passos de `100 DPI`).
  - Taxa de atualização (*Polling Rate*): `125 Hz`, `250 Hz`, `500 Hz` e `1000 Hz`.
- **Funções Avançadas Desbloqueadas do Firmware**:
  - **Motion Sync**, **Ripple Control** e **Angle Snapping (Correção Linear)**.
  - **Altura de Corte (LOD)**: `1.0 mm` ou `2.0 mm`.
  - **Tempo de Debounce do Clique**: ajuste fino de `2 ms` a `30 ms`.
  - **Direção da Roda de Scroll**: Normal ou Invertido.
  - **Iluminação RGB** (7 modos) + opção de desligar LED ao mover o mouse para economia de bateria.
  - **Gerenciamento de Energia**: timer de suspensão (`1` a `60` min) e despertar ao mover.
- **Mapeamento Interativo de 6 Botões**:
  - Funções de mouse, multimídia, atalhos do sistema e captura direta de combinações de teclado (`Ctrl`, `Shift`, `Alt`, `Win` + Tecla).
- **Modo Inteligente (Smart Sync) e Segundo Plano**:
  - Cache persistente local sincronizado automaticamente com cada alteração feita no app.
  - Monitoramento nativo em Rust que detecta resets de firmware, reconexões USB/2.4G e retorno do modo sleep para restaurar o cache no mouse automaticamente (preservando trocas feitas no botão físico de DPI).
  - Toggles opcionais de **Minimizar para a bandeja ao fechar (System Tray)** e **Iniciar com o Windows (minimizado na bandeja)**.
- **Sistema de Perfis e Backups**:
  - Biblioteca local de perfis com restauração em 1 clique e exportação/importação de arquivos `.json` via diálogos nativos do Windows.
- **Interface Multidioma**:
  - Português (`PT-BR`) e Inglês (`EN`) com barra de título customizada sem bordas nativas.

---

## Como Usar a Versão Portátil (Sem Instalação)

1. Copie ou extraia o executável `dist-portable/K-Snake-X11-Control-Center.exe` para qualquer pasta do computador.
2. Execute `K-Snake-X11-Control-Center.exe` diretamente (nenhum runtime extra é necessário).

---

## Compilando a partir do Código-Fonte

### Pré-requisitos
- Rust (`stable`)
- Windows SDK / MinGW-w64

### Comandos
```powershell
cargo test --manifest-path src-tauri/Cargo.toml
cargo build --release --manifest-path src-tauri/Cargo.toml
```

O binário final é gerado em `src-tauri/target/release/ksnake-x11-control.exe`.

---

## Créditos

- Autor: **[dluccz](https://github.com/dluccz)**
- Website: **[https://dluc.cz/](https://dluc.cz/)**
