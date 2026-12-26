//! Aba Configurações: escopo Cliente/Host, categorias e linhas de opção.
use super::{
    components::{
        Btn, badge, btn, dropdown, group, input, note, number, opt_row, rows, seg_item, seg_track,
        slider, switch,
    },
    state::{NumKind, Scope, mbps_text},
    theme::{RADIUS_SM, Theme, tint},
};
use crate::{
    HostField, Lobby,
    settings::{AppSettings, READY_PROFILES},
};
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px, rgb};
use stream_access::profile::{aspect_ratio_label, auto_kbps};

pub(crate) const CLIENT_CATS: [&str; 5] = ["Tela", "Vídeo", "Áudio", "Entrada", "Extras"];

const DEFAULT_FPS: u16 = 60;
const MAX_KBPS: [u32; 5] = [0, 150_000, 50_000, 25_000, 12_000];
const ENCODERS: [(&str, &str); 5] = [
    ("auto", "Automático (GPU)"),
    ("nvenc", "NVENC (NVIDIA)"),
    ("amf", "AMF (AMD)"),
    ("qsv", "QSV (Intel)"),
    ("cpu", "CPU (libx264)"),
];
/// Linux offers what `stream-capture --probe` opened; without it, the NVIDIA and CPU paths of ffmpeg.
fn linux_encoders(probed: &[String]) -> Vec<(&'static str, &'static str)> {
    let has = |suffix: &str| probed.iter().any(|name| name.ends_with(suffix));
    let mut list = vec![ENCODERS[0]];
    if probed.is_empty() || has("_nvenc") {
        list.push(ENCODERS[1]);
    }
    if has("_vaapi") {
        list.push(("vaapi", "VA-API (Intel/AMD)"));
    }
    if has("_v4l2m2m") {
        list.push(("v4l2m2m", "V4L2 (chip da placa)"));
    }
    list.push(ENCODERS[4]);
    list
}

fn encoder_choices(probed: &[String]) -> Vec<(&'static str, &'static str)> {
    if cfg!(target_os = "linux") {
        linux_encoders(probed)
    } else {
        ENCODERS.to_vec()
    }
}

const WEBCAM: [(&str, &str); 3] = [
    ("off", "Desativada"),
    ("obs", "Apps (OBS Virtual Camera · 640×360)"),
    ("preview", "Prévia na janela do Host (160×90)"),
];

fn text(value: impl Into<SharedString>) -> Option<SharedString> {
    Some(value.into())
}

impl Lobby {
    /// Bitrate que o modo automático usaria agora.
    pub(crate) fn auto_bitrate_kbps(&self) -> u32 {
        let (w, h) = self.effective_client_dims();
        let auto = auto_kbps(w, h, self.settings.client.fps);
        if self.settings.client.yuv444 {
            ((u64::from(auto) * 150) / 100).min(500_000) as u32
        } else {
            auto
        }
    }

    pub(crate) fn render_config(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let host = self.ui.scope == Scope::Host;
        let scope = seg_track(t)
            .flex_nowrap()
            .mb(px(8.))
            .child(
                seg_item(t, "scope-client", "Cliente", !host)
                    .flex_1()
                    .on_click(cx.listener(|s, _, _, cx| s.set_scope(Scope::Client, cx))),
            )
            .child(
                seg_item(t, "scope-host", "Host", host)
                    .flex_1()
                    .on_click(cx.listener(|s, _, _, cx| s.set_scope(Scope::Host, cx))),
            );
        let cats: &[&str] = if host { &["Host"] } else { &CLIENT_CATS };
        let cat = self.ui.cat.min(cats.len() - 1);
        let nav = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(px(176.))
            .gap(px(2.))
            .child(scope)
            .children(cats.iter().enumerate().map(|(i, name)| {
                let active = i == cat;
                let hover = tint(t.text, 0.07);
                div()
                    .id(("cat", i))
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(RADIUS_SM))
                    .cursor_pointer()
                    .when(active, |d| d.bg(tint(t.accent, 0.20)))
                    .when(!active, |d| d.hover(move |s| s.bg(hover)))
                    .child(*name)
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.commit_number();
                        s.ui.menu = None;
                        s.ui.cat = i;
                        cx.notify();
                    }))
            }));
        let items = if host {
            self.host_options_rows(t, cx)
        } else {
            match cat {
                0 => self.screen_rows(t, cx),
                1 => self.video_rows(t, cx),
                2 => self.audio_rows(t, cx),
                3 => self.input_rows(t, cx),
                _ => self.extra_rows(t, cx),
            }
        };
        div()
            .flex()
            .items_start()
            .gap(px(16.))
            .child(nav)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .max_w(px(720.))
                    .gap(px(8.))
                    .when(!host, |d| {
                        d.child(group(t).child(self.profile_setting(t, cx)))
                    })
                    .child(group(t).children(rows(t, items)))
                    .when_some(self.devices.notice.filter(|_| host), |d, message| {
                        d.child(
                            div()
                                .px(px(12.))
                                .py(px(8.))
                                .rounded(px(RADIUS_SM))
                                .border_1()
                                .border_color(tint(t.warn, 0.5))
                                .text_color(rgb(t.tone_text(t.warn)))
                                .child(message),
                        )
                    })
                    .child(note(
                        t,
                        if host {
                            "As alterações são salvas automaticamente e aplicadas enquanto nenhuma sessão estiver ativa. Controle, microfone, webcam, clipboard, Monitor Virtual e apps são liberados por cliente em Dispositivos pareados."
                        } else {
                            "As alterações são salvas automaticamente e valem para a próxima conexão."
                        },
                    )),
            )
            .into_any_element()
    }

    /// O perfil em uso fica no topo de todas as categorias: é nele que as mudanças abaixo são salvas.
    fn profile_setting(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let custom = &self.settings.profiles;
        let (ids, labels): (Vec<String>, Vec<String>) = READY_PROFILES
            .iter()
            .map(|p| (p.id.to_owned(), p.title.to_owned()))
            .chain(custom.iter().map(|p| (p.id.clone(), p.name.clone())))
            .unzip();
        let selected = ids
            .iter()
            .position(|id| *id == self.settings.profile)
            .unwrap_or(0);
        let pick = dropdown(
            self,
            t,
            "profile",
            labels,
            selected,
            210.,
            cx,
            move |s, i, cx| {
                if let Some(id) = ids.get(i) {
                    s.pick_profile(id, cx);
                }
            },
        );
        let full = custom.len() >= AppSettings::MAX_PROFILES;
        opt_row(
            t,
            "Perfil",
            text(if self.settings.ready_profile().is_some() {
                "Perfil pronto: os ajustes dele ficam travados. Crie um perfil para mudar tudo."
            } else {
                "O que você mudar aqui fica salvo neste perfil."
            }),
            self.ui.highlighted("profile"),
            div().flex().items_center().gap(px(8.)).child(pick).child(
                btn(
                    t,
                    "config-new-profile",
                    "Criar perfil",
                    Btn::default().sm().off(full),
                )
                .when(!full, |b| {
                    b.on_click(cx.listener(|s, _, _, cx| s.act("new-profile", cx)))
                }),
            ),
        )
    }

    /// Dica do ajuste, ou o aviso de que o perfil pronto não deixa mexer nele.
    fn fixed_hint(&self, setting: &str, hint: impl Into<SharedString>) -> Option<SharedString> {
        if self.settings.is_fixed(setting) {
            text(format!(
                "Fixo no perfil {}.",
                self.settings.profile_title(&self.settings.profile)
            ))
        } else {
            text(hint)
        }
    }

    pub(crate) fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        self.commit_number();
        self.ui.menu = None;
        self.host_focus = HostField::None;
        self.ui.scope = scope;
        self.ui.cat = 0;
        if scope == Scope::Host {
            self.devices.refresh_hardware();
        }
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    fn switch_row(
        &self,
        t: &Theme,
        key: &'static str,
        title: &'static str,
        hint: Option<SharedString>,
        on: bool,
        action: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let fixed = self.settings.is_fixed(key);
        opt_row(
            t,
            title,
            hint,
            self.ui.highlighted(key),
            switch(t, key, on)
                .when(fixed, |d| d.opacity(0.45).cursor_default())
                .when(!fixed, |d| {
                    d.on_click(cx.listener(move |s, _, _, cx| {
                        s.commit_number();
                        s.act(action, cx)
                    }))
                }),
        )
    }

    /// Linha com barra, campo digitável e "Padrão" (o espaço fica reservado).
    #[allow(clippy::too_many_arguments)]
    fn range_row(
        &self,
        t: &Theme,
        kind: NumKind,
        title: &'static str,
        hint: Option<SharedString>,
        value: String,
        unit: &'static str,
        frac: f32,
        changed: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (key, reset_id) = match kind {
            NumKind::Scale => ("scale", "reset-scale"),
            NumKind::Fps => ("fps", "reset-fps"),
            _ => ("bitrate", "reset-bitrate"),
        };
        let bar = slider(self, t, key, frac, cx, move |s, f| {
            s.ui.number = None;
            let c = &mut s.settings.client;
            match kind {
                NumKind::Scale => c.resolution_scale = 50 + (f * 150.).round() as u16,
                NumKind::Fps => c.fps = 10 + (f * 490.).round() as u16,
                _ => c.bitrate_kbps = 500 + (f * 999.).round() as u32 * 500,
            }
        });
        let reset = btn(t, reset_id, "Padrão", Btn::ghost().sm().icon("reset"))
            .when(!changed, |b| b.invisible())
            .when(changed, |b| {
                b.on_click(cx.listener(move |s, _, _, cx| {
                    s.ui.number = None;
                    let c = &mut s.settings.client;
                    match kind {
                        NumKind::Scale => c.resolution_scale = 100,
                        NumKind::Fps => c.fps = DEFAULT_FPS,
                        _ => c.bitrate_kbps = 0,
                    }
                    let _ = s.settings.save();
                    cx.notify();
                }))
            });
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(13.))
            .py(px(9.))
            .when(self.ui.highlighted(key), |d| d.bg(tint(t.accent, 0.18)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(150.))
                    .flex_shrink_0()
                    .child(div().font_weight(FontWeight::MEDIUM).child(title))
                    .when_some(hint, |d, h| d.child(note(t, h))),
            )
            .child(bar)
            .child(number(self, t, kind, value, unit, cx))
            .child(reset)
            .into_any_element()
    }

    fn screen_rows(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let c = &self.settings.client;
        let target = c.display_target.as_str();
        let display_hint = match target {
            "virtual" => {
                "Cria um monitor virtual isolado no Host com a resolução abaixo (não altera a tela física)."
            }
            "host_match" => {
                "Ajusta temporariamente o monitor físico do Host (Windows) e restaura ao sair."
            }
            _ => "Usa o monitor físico atual do Host com escala automática.",
        };
        let target_seg = seg_track(t)
            .child(
                seg_item(
                    t,
                    "client-display-host",
                    "Monitor do Host",
                    target == "host",
                )
                .on_click(cx.listener(|s, _, _, cx| s.act("client-display-host", cx))),
            )
            .child(
                seg_item(
                    t,
                    "client-display-match",
                    "Ajustar monitor",
                    target == "host_match",
                )
                .on_click(cx.listener(|s, _, _, cx| s.act("client-display-match", cx))),
            )
            .child(
                seg_item(
                    t,
                    "client-display-virtual",
                    "Monitor Virtual",
                    target == "virtual",
                )
                .on_click(cx.listener(|s, _, _, cx| s.act("client-display-virtual", cx))),
            );
        let mut values: Vec<&'static str> = Vec::new();
        let mut labels: Vec<String> = Vec::new();
        if let Some((w, h)) = self.client_native_size {
            values.push("client_native");
            labels.push(format!(
                "Tela do Cliente · {w}×{h} ({})",
                aspect_ratio_label(w, h)
            ));
        }
        for (value, label) in [
            ("host_native", "Nativa do Host"),
            ("720p", "720p · 1280×720"),
            ("1080p", "1080p · 1920×1080"),
            ("1440p", "1440p · 2560×1440"),
            ("2560x1080", "Ultrawide · 2560×1080"),
            ("3440x1440", "Ultrawide QHD · 3440×1440"),
            ("4k", "4K UHD · 3840×2160"),
            ("custom", "Personalizada"),
        ] {
            values.push(value);
            labels.push(label.to_owned());
        }
        let current = match c.resolution.as_str() {
            "client_safe" => "client_native",
            other => other,
        };
        let selected = values
            .iter()
            .position(|v| *v == current)
            .or_else(|| values.iter().position(|v| *v == "host_native"))
            .unwrap_or(0);
        let resolution = dropdown(
            self,
            t,
            "res",
            labels,
            selected,
            260.,
            cx,
            move |s, i, _| {
                if let Some(value) = values.get(i) {
                    s.settings.client.resolution = (*value).to_owned();
                    let _ = s.settings.save();
                }
            },
        );
        let (eff_w, eff_h) = self.effective_client_dims();
        let output = if eff_w == 0 || eff_h == 0 {
            "segue o Host".to_owned()
        } else {
            format!(
                "saída {eff_w}×{eff_h} ({})",
                aspect_ratio_label(eff_w, eff_h)
            )
        };
        let mut out = vec![
            opt_row(
                t,
                "Monitor no Host",
                text(display_hint),
                self.ui.highlighted("display"),
                target_seg,
            ),
            opt_row(
                t,
                "Resolução",
                None,
                self.ui.highlighted("resolution"),
                resolution,
            ),
        ];
        if target == "virtual" {
            out.insert(
                1,
                self.switch_row(
                    t,
                    "only-virtual",
                    "Apagar as outras telas",
                    text("Só o monitor virtual fica ligado no Host. As telas voltam ao sair."),
                    c.only_virtual,
                    "client-toggle-only-virtual",
                    cx,
                ),
            );
        }
        if c.resolution == "custom" {
            out.push(opt_row(
                t,
                "Largura personalizada",
                text(format!(
                    "640–7680 · proporção {}",
                    aspect_ratio_label(c.custom_width, c.custom_height)
                )),
                false,
                number(
                    self,
                    t,
                    NumKind::Width,
                    c.custom_width.to_string(),
                    "px",
                    cx,
                ),
            ));
            out.push(opt_row(
                t,
                "Altura personalizada",
                text("360–4320"),
                false,
                number(
                    self,
                    t,
                    NumKind::Height,
                    c.custom_height.to_string(),
                    "px",
                    cx,
                ),
            ));
        }
        out.push(self.range_row(
            t,
            NumKind::Scale,
            "Escala de resolução",
            text(output),
            c.resolution_scale.to_string(),
            "%",
            (f32::from(c.resolution_scale) - 50.) / 150.,
            c.resolution_scale != 100,
            cx,
        ));
        out.push(self.switch_row(
            t,
            "fullscreen",
            "Tela cheia sem bordas",
            text("Atalho durante a sessão: Ctrl+Alt+Shift+X."),
            c.fullscreen,
            "client-toggle-fullscreen",
            cx,
        ));
        out
    }

    fn video_rows(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let c = &self.settings.client;
        let auto = c.bitrate_kbps == 0;
        let kbps = if auto {
            self.auto_bitrate_kbps()
        } else {
            c.bitrate_kbps
        };
        let codec_fixed = self.settings.is_fixed("codec");
        let session_fixed = self.settings.is_fixed("session");
        let game = c.session_mode == "game";
        let session = seg_track(t)
            .when(session_fixed, |d| d.opacity(0.45))
            .children(
                [
                    ("client-mode-desktop", "Imagem", !game),
                    ("client-mode-game", "Menos atraso", game),
                ]
                .into_iter()
                .map(|(id, label, on)| {
                    seg_item(t, id, label, on)
                        .when(session_fixed, |d| d.cursor_default())
                        .when(!session_fixed, |d| {
                            d.on_click(cx.listener(move |s, _, _, cx| s.act(id, cx)))
                        })
                }),
            );
        let codec = seg_track(t)
            .when(codec_fixed, |d| d.opacity(0.45))
            .children(
                [
                    ("auto", "Auto"),
                    ("h264", "H.264"),
                    ("hevc", "HEVC"),
                    ("av1", "AV1"),
                ]
                .into_iter()
                .map(|(value, label)| {
                    seg_item(t, label, label, c.codec == value)
                        .when(codec_fixed, |d| d.cursor_default())
                        .when(!codec_fixed, |d| {
                            d.on_click(cx.listener(move |s, _, _, cx| {
                                s.settings.client.codec = value.to_owned();
                                let _ = s.settings.save();
                                cx.notify();
                            }))
                        })
                }),
            );
        let codec_hint = match c.codec.as_str() {
            "h264" => "H.264: o mais compatível.",
            "hevc" => "HEVC / H.265: mais nitidez.",
            "av1" => "AV1: experimental.",
            _ => "Automático prioriza HEVC por hardware quando disponível.",
        };
        let auto_switch =
            switch(t, "bitrate-auto", auto).on_click(cx.listener(move |s, _, _, cx| {
                s.ui.number = None;
                s.settings.client.bitrate_kbps = if s.settings.client.bitrate_kbps == 0 {
                    s.auto_bitrate_kbps().clamp(500, 500_000)
                } else {
                    0
                };
                let _ = s.settings.save();
                cx.notify();
            }));
        vec![
            self.range_row(
                t,
                NumKind::Fps,
                "Taxa de quadros",
                text("10–500 fps"),
                c.fps.to_string(),
                "fps",
                (f32::from(c.fps) - 10.) / 490.,
                c.fps != DEFAULT_FPS,
                cx,
            ),
            opt_row(
                t,
                "Bitrate automático",
                text("Usa a fórmula de área + FPS do Artemis."),
                self.ui.highlighted("bitrate"),
                auto_switch,
            ),
            self.range_row(
                t,
                NumKind::Bitrate,
                "Bitrate",
                text(if auto { "Automático" } else { "Valor manual" }),
                mbps_text(kbps),
                "Mbps",
                (kbps.saturating_sub(500)) as f32 / 499_500.,
                !auto,
                cx,
            ),
            opt_row(
                t,
                "Prioridade",
                self.fixed_hint(
                    "session",
                    if game {
                        "O Host prepara o vídeo para responder mais rápido."
                    } else {
                        "O Host cuida mais da imagem parada."
                    },
                ),
                self.ui.highlighted("session"),
                session,
            ),
            opt_row(
                t,
                "Codec de vídeo",
                self.fixed_hint("codec", codec_hint),
                self.ui.highlighted("codec"),
                codec,
            ),
            self.switch_row(
                t,
                "yuv444",
                "Texto nítido (YUV 4:4:4)",
                self.fixed_hint(
                    "yuv444",
                    "Letras coloridas sem borrão. Precisa do codec Auto ou HEVC.",
                ),
                c.yuv444,
                "client-toggle-yuv444",
                cx,
            ),
            self.switch_row(
                t,
                "hdr",
                "10 bits",
                text("Usa 10 bits quando cliente e host suportam."),
                c.hdr,
                "client-toggle-hdr",
                cx,
            ),
            self.switch_row(
                t,
                "vsync",
                "V-Sync (evita tearing)",
                self.fixed_hint(
                    "vsync",
                    "Sincroniza com o monitor (desligado reduz a latência).",
                ),
                c.vsync,
                "client-toggle-vsync",
                cx,
            ),
            self.switch_row(
                t,
                "pacing",
                "Suavização de quadros (Frame Pacing)",
                text("Reduz engasgos em conexões com jitter."),
                c.frame_pacing,
                "client-toggle-frame-pacing",
                cx,
            ),
            self.switch_row(
                t,
                "overlay",
                "Overlay de estatísticas",
                text("Métricas ao vivo (Ctrl+Alt+Shift+O)."),
                c.overlay,
                "client-toggle-overlay",
                cx,
            ),
        ]
    }

    fn audio_rows(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let c = &self.settings.client;
        let surround = c.audio_channels == "5.1";
        let channels = seg_track(t)
            .child(
                seg_item(t, "channels-stereo", "Estéreo (2.0)", !surround).when(surround, |i| {
                    i.on_click(cx.listener(|s, _, _, cx| s.act("client-cycle-audio-channels", cx)))
                }),
            )
            .child(
                seg_item(t, "channels-surround", "5.1 Surround", surround).when(!surround, |i| {
                    i.on_click(cx.listener(|s, _, _, cx| s.act("client-cycle-audio-channels", cx)))
                }),
            );
        let mut out = vec![
            self.switch_row(
                t,
                "audio",
                "Ouvir som do computador",
                text("Reproduzir o áudio enviado pelo host."),
                c.audio,
                "client-toggle-audio",
                cx,
            ),
            self.switch_row(
                t,
                "mute-host",
                "Tocar só aqui",
                text("O Host fica sem som durante a sessão. O som volta ao sair."),
                c.mute_host,
                "client-toggle-mute-host",
                cx,
            ),
            opt_row(
                t,
                "Canais de áudio",
                text("Surround 5.1 quando suportado."),
                self.ui.highlighted("channels"),
                channels,
            ),
        ];
        if cfg!(windows) {
            out.push(self.switch_row(
                t,
                "mic",
                "Enviar microfone",
                text("Compartilhar voz com o host se permitido lá (Ctrl+Alt+Shift+F8 silencia)."),
                c.microphone,
                "client-toggle-mic",
                cx,
            ));
        }
        out
    }

    fn input_rows(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let c = &self.settings.client;
        let mouse_fixed = self.settings.is_fixed("mouse");
        let mouse = seg_track(t)
            .when(mouse_fixed, |d| d.opacity(0.45))
            .children(
                [
                    ("client-mouse-auto", "Automático", "auto"),
                    ("client-mouse-absolute", "Desktop", "absolute"),
                    ("client-mouse-relative", "Jogo", "relative"),
                ]
                .into_iter()
                .map(|(id, label, value)| {
                    seg_item(t, id, label, c.pointer_mode == value)
                        .when(mouse_fixed, |d| d.cursor_default())
                        .when(!mouse_fixed, |d| {
                            d.on_click(cx.listener(move |s, _, _, cx| s.act(id, cx)))
                        })
                }),
            );
        let shortcuts = c.capture_system_shortcuts.as_str();
        let shortcuts_hint = match shortcuts {
            "never" => "Alt+Tab, Win e atalhos do sistema permanecem no cliente.",
            "always" => {
                "Passa Alt+Tab, Win, Cmd+Tab, Ctrl+Shift+Esc e PrintScreen ao host em janela e tela cheia."
            }
            _ => "Passa atalhos do sistema ao host automaticamente em tela cheia.",
        };
        let item = |id: &'static str, label: &'static str, value: &str, cx: &mut Context<Self>| {
            seg_item(t, id, label, shortcuts == value)
                .on_click(cx.listener(move |s, _, _, cx| s.act(id, cx)))
        };
        let system = seg_track(t)
            .child(item("client-shortcuts-never", "Nunca", "never", cx))
            .child(item(
                "client-shortcuts-fullscreen",
                "Tela cheia",
                "fullscreen",
                cx,
            ))
            .child(item("client-shortcuts-always", "Sempre", "always", cx));
        vec![
            opt_row(
                t,
                "Modo do mouse",
                self.fixed_hint(
                    "mouse",
                    "Automático segue este computador e só muda quando um jogo captura o mouse. Ctrl+Alt+Shift: Z libera, M alterna.",
                ),
                self.ui.highlighted("mouse"),
                mouse,
            ),
            opt_row(
                t,
                "Atalhos do sistema no Host",
                text(format!("{shortcuts_hint} Ctrl+Alt+Shift+K alterna.")),
                self.ui.highlighted("shortcuts"),
                system,
            ),
        ]
    }

    fn extra_rows(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let c = &self.settings.client;
        let selected = WEBCAM
            .iter()
            .position(|(v, _)| *v == c.webcam_mode)
            .unwrap_or(0);
        let webcam = dropdown(
            self,
            t,
            "webcam",
            WEBCAM.iter().map(|(_, l)| (*l).to_owned()).collect(),
            selected,
            270.,
            cx,
            |s, i, _| {
                if let Some((value, _)) = WEBCAM.get(i) {
                    s.settings.client.webcam_mode = (*value).to_owned();
                    let _ = s.settings.save();
                }
            },
        );
        vec![
            self.switch_row(
                t,
                "clipboard",
                "Área de transferência (texto, imagens, arquivos)",
                text("Troca o que for copiado nos dois sentidos."),
                c.clipboard,
                "client-toggle-clip",
                cx,
            ),
            self.switch_row(
                t,
                "library",
                "Biblioteca de aplicativos",
                text("Mostra os apps autorizados pelo host durante a sessão."),
                c.library,
                "client-toggle-lib",
                cx,
            ),
            opt_row(t, "Webcam", None, self.ui.highlighted("webcam"), webcam),
            self.switch_row(
                t,
                "debug",
                "Modo Debug & logs de sessão",
                text("Registra detalhes extras nos arquivos de log."),
                self.settings.debug_logs,
                "toggle-debug-logs",
                cx,
            ),
        ]
    }

    fn host_options_rows(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let h = &self.settings.host;
        let (vd_text, vd_ok) = self.devices.virtual_display_status();
        let (screens, screen) = self.devices.screen_choices();
        let screen_pick = dropdown(
            self,
            t,
            "host-screen",
            screens,
            screen,
            250.,
            cx,
            |s, i, _| {
                s.devices.set_screen(i);
                s.persist_and_apply_host_settings();
            },
        );
        let covers = self.devices.cover_choices();
        let cover_pick = if cfg!(target_os = "linux") {
            note(t, "Indisponível no Linux").into_any_element()
        } else if covers.is_empty() {
            note(t, "Requer 2ª tela").into_any_element()
        } else {
            let selected = covers
                .iter()
                .position(|(i, _)| *i == self.devices.cover())
                .map_or(0, |p| p + 1);
            let labels = std::iter::once("Desligada".to_owned())
                .chain(covers.iter().map(|(_, n)| n.clone()))
                .collect();
            dropdown(
                self,
                t,
                "host-cover",
                labels,
                selected,
                250.,
                cx,
                move |s, i, _| {
                    let cover = i
                        .checked_sub(1)
                        .and_then(|p| covers.get(p))
                        .map_or(0, |(index, _)| *index);
                    s.devices.set_cover(cover);
                    s.persist_and_apply_host_settings();
                },
            )
        };
        let bitrate_labels: Vec<String> = MAX_KBPS
            .iter()
            .map(|v| match v {
                0 => "Sem limite (500 Mbps)".to_owned(),
                v => format!("{} Mbps", v / 1000),
            })
            .collect();
        let bitrate_selected = MAX_KBPS.iter().position(|v| *v == h.max_bitrate_kbps);
        // Valor definido fora da lista (arquivo editado) continua aparecendo.
        let (bitrate_labels, bitrate_selected) = match bitrate_selected {
            Some(i) => (bitrate_labels, i),
            None => {
                let mut labels = bitrate_labels;
                labels.push(format!("{} Mbps", h.max_bitrate_kbps / 1000));
                let last = labels.len() - 1;
                (labels, last)
            }
        };
        let ceiling = dropdown(
            self,
            t,
            "host-bitrate",
            bitrate_labels,
            bitrate_selected,
            220.,
            cx,
            |s, i, _| {
                if let Some(value) = MAX_KBPS.get(i) {
                    s.settings.host.max_bitrate_kbps = *value;
                    s.persist_and_apply_host_settings();
                }
            },
        );
        let encoders = encoder_choices(self.devices.encoders());
        let encoder = dropdown(
            self,
            t,
            "host-encoder",
            encoders.iter().map(|(_, l)| (*l).to_owned()).collect(),
            encoders
                .iter()
                .position(|(v, _)| *v == h.encoder_backend)
                .unwrap_or(0),
            220.,
            cx,
            move |s, i, _| {
                if let Some((value, _)) = encoders.get(i) {
                    s.settings.host.encoder_backend = (*value).to_owned();
                    s.persist_and_apply_host_settings();
                }
            },
        );
        let (voices, voice) = self.devices.mic_choices();
        let voice_pick = dropdown(self, t, "host-mic", voices, voice, 270., cx, |s, i, _| {
            s.devices.set_mic(i);
            s.persist_and_apply_host_settings();
        });
        let sound =
            switch(t, "host-audio", self.devices.sound()).on_click(cx.listener(|s, _, _, cx| {
                s.devices.toggle_sound();
                s.persist_and_apply_host_settings();
                cx.notify();
            }));
        let desktop = h.default_grant_is_desktop();
        let grant = seg_track(t)
            .child(
                seg_item(t, "grant-desktop", "Controle completo", desktop).when(!desktop, |i| {
                    i.on_click(cx.listener(|s, _, _, cx| s.act("host-toggle-grant", cx)))
                }),
            )
            .child(
                seg_item(t, "grant-view", "Só visualizar", !desktop).when(desktop, |i| {
                    i.on_click(cx.listener(|s, _, _, cx| s.act("host-toggle-grant", cx)))
                }),
            );
        let (catalog_on, catalog_count, catalog_path) = self.devices.catalog();
        let catalog_status = if catalog_on {
            format!("ativo ({catalog_count} itens)")
        } else if catalog_count > 0 {
            format!("pronto ({catalog_count} itens)")
        } else {
            "nenhum catálogo".to_owned()
        };
        let catalog_switch =
            switch(t, "host-catalog", catalog_on).on_click(cx.listener(|s, _, _, cx| {
                s.devices.toggle_catalog();
                s.apply_host_settings_keeping_notice();
                cx.notify();
            }));
        let catalog_field = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .px(px(13.))
            .py(px(9.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child("Arquivo do catálogo ou aplicativo"),
                    )
                    .child(note(
                        t,
                        catalog_path.map_or_else(
                            || {
                                "Cole (Ctrl/Cmd+V) o caminho de um catálogo .json ou de um .exe."
                                    .to_owned()
                            },
                            |p| format!("Em uso: {}", p.display()),
                        ),
                    )),
            )
            .child(
                input(
                    t,
                    "catalog-path",
                    &self.ui.catalog_path,
                    self.host_focus == HostField::CatalogPath,
                    "Caminho completo do arquivo",
                )
                .on_click(cx.listener(|s, _, _, cx| {
                    s.commit_number();
                    s.host_focus = HostField::CatalogPath;
                    cx.notify();
                })),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(
                        btn(t, "catalog-use", "Usar catálogo", Btn::default().sm())
                            .on_click(cx.listener(|s, _, _, cx| s.apply_catalog(false, cx))),
                    )
                    .child(
                        btn(t, "catalog-add", "Adicionar .exe", Btn::default().sm())
                            .on_click(cx.listener(|s, _, _, cx| s.apply_catalog(true, cx))),
                    ),
            )
            .into_any_element();
        let camera = self.devices.camera_ready();
        vec![
            opt_row(
                t,
                "Monitor Virtual",
                None,
                self.ui.highlighted("host-vd"),
                badge(t, vd_text, if vd_ok { t.ok } else { t.muted }),
            ),
            opt_row(
                t,
                "Monitor físico padrão",
                text("Usado quando o cliente escolhe o monitor físico do Host."),
                self.ui.highlighted("host-screen"),
                screen_pick,
            ),
            opt_row(
                t,
                "Cortina de privacidade",
                text("Escurece outra tela durante a sessão (Ctrl+Alt+Shift+F10 sai)."),
                self.ui.highlighted("host-cover"),
                cover_pick,
            ),
            opt_row(
                t,
                "Teto máximo de bitrate",
                text("Limita qualquer cliente conectado a este computador."),
                self.ui.highlighted("host-bitrate"),
                ceiling,
            ),
            opt_row(
                t,
                "Encoder de hardware",
                text("Priorize a GPU para latência mínima."),
                self.ui.highlighted("host-encoder"),
                encoder,
            ),
            opt_row(
                t,
                "Enviar som do computador",
                None,
                self.ui.highlighted("host-audio"),
                sound,
            ),
            opt_row(
                t,
                "Saída da voz do cliente",
                text(if cfg!(target_os = "linux") {
                    "Escolha a saída que alimenta o seu microfone virtual."
                } else {
                    "Detecta CABLE Input / BlackHole automaticamente."
                }),
                self.ui.highlighted("host-mic"),
                voice_pick,
            ),
            opt_row(
                t,
                "Webcam do cliente",
                None,
                false,
                badge(
                    t,
                    if camera {
                        "OBS Virtual Camera pronta"
                    } else {
                        "Prévia na janela (160×90)"
                    },
                    if camera { t.ok } else { t.muted },
                ),
            ),
            self.switch_row(
                t,
                "host-auto",
                "Receber conexões ao abrir o app",
                text("Mantém o Host pronto sem ativar manualmente."),
                h.auto_listen,
                "host-toggle-auto",
                cx,
            ),
            opt_row(
                t,
                "Permissão padrão ao parear",
                text("Vale para a senha permanente e como valor inicial do PIN."),
                self.ui.highlighted("host-grant"),
                grant,
            ),
            opt_row(
                t,
                "Biblioteca autorizada (EXT1)",
                text(catalog_status),
                self.ui.highlighted("host-catalog"),
                catalog_switch,
            ),
            catalog_field,
            opt_row(
                t,
                "Restaurar tela",
                text("Desfaz a troca de modo feita no monitor durante uma sessão."),
                self.ui.highlighted("host-restore"),
                btn(t, "restore-display", "Restaurar tela", Btn::danger().sm()).on_click(
                    cx.listener(|s, _, _, cx| {
                        s.devices.restore_display();
                        cx.notify();
                    }),
                ),
            ),
            self.switch_row(
                t,
                "debug",
                "Modo Debug & logs de sessão",
                text("Registra detalhes extras nos arquivos de log."),
                self.settings.debug_logs,
                "toggle-debug-logs",
                cx,
            ),
        ]
    }

    /// Usa o caminho digitado como catálogo, ou adiciona o executável a ele.
    pub(crate) fn apply_catalog(&mut self, add_program: bool, cx: &mut Context<Self>) {
        let raw = self.ui.catalog_path.clone();
        if raw.trim().is_empty() {
            self.toast("Cole o caminho do arquivo no campo acima.");
        } else {
            if add_program {
                self.devices.add_catalog_exe(&raw);
            } else {
                self.devices.use_catalog(&raw);
            }
            self.apply_host_settings_keeping_notice();
        }
        cx.notify();
    }

    /// Reabrir o host limpa o aviso dos dispositivos; o resultado da ação precisa continuar na tela.
    fn apply_host_settings_keeping_notice(&mut self) {
        let notice = self.devices.notice;
        self.persist_and_apply_host_settings();
        self.devices.notice = notice;
    }
}
