use super::*;
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use cpal::traits::{DeviceTrait, HostTrait};
use std::sync::Arc;
#[derive(Default)]
pub struct Devices {
    pub editing: bool,
    clip: bool,
    camera: bool,
    apps: bool,
    registered: bool,
    #[cfg(windows)]
    writer: Option<virtual_camera::obs::Camera>,
    sound: bool,
    outputs: Vec<String>,
    screens: Vec<(String, String)>,
    mic: usize,
    screen: usize,
    token: Option<String>,
    sequence: u32,
    pub preview: Option<Arc<gpui::RenderImage>>,
    stale: Vec<Arc<gpui::RenderImage>>,
    last: Option<std::time::Instant>,
    active: u8,
    pub notice: Option<&'static str>,
}
#[cfg(windows)]
fn sequence() -> u32 {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetClipboardSequenceNumber() -> u32;
    }
    // No parameters or borrowed data.
    unsafe { GetClipboardSequenceNumber() }
}
#[cfg(not(windows))]
fn sequence() -> u32 {
    0
}
impl Devices {
    pub fn clear(&mut self) {
        #[cfg(windows)]
        {
            self.writer = None;
        }
        self.token = None;
        self.active = 0;
        self.notice = None;
        self.stale.extend(self.preview.take());
        self.last = None;
    }
    pub fn release(&mut self, window: &mut Window) {
        for image in self.stale.drain(..) {
            let _ = window.drop_image(image);
        }
    }
    pub fn open(&mut self) {
        self.editing = true;
        let previous = self.options();
        self.clear();
        self.outputs = cpal::default_host()
            .output_devices()
            .into_iter()
            .flatten()
            .filter_map(|d| d.name().ok())
            .collect();
        self.registered = false;
        #[cfg(windows)]
        {
            let mut reg = Command::new("reg.exe");
            quick::quiet(&mut reg);
            self.registered = reg
                .args([
                    "query",
                    r"HKCR\CLSID\{860BB310-5D01-11D0-BD3B-00A0C911CE86}\Instance",
                    "/s",
                    "/f",
                    "OBS Virtual Camera",
                    "/d",
                    "/e",
                ])
                .output()
                .is_ok_and(|out| out.status.success());
        }
        self.apps &= self.registered;
        self.screens.clear();
        if let Ok(path) = std::env::current_exe() {
            let mut cmd = Command::new(path.with_file_name("stream.exe"));
            quick::quiet(&mut cmd);
            if let Ok(out) = cmd.arg("displays").output() {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    if let Some((key, name)) = line.split_once(' ')
                        && !name.ends_with("indisponível")
                    {
                        self.screens.push((key.into(), name.into()));
                    }
                }
            }
        }
        self.screen = 0;
        self.mic = 0;
        for (key, value) in previous {
            if key == "STREAM_MIC_RETURN" {
                self.mic = self
                    .outputs
                    .iter()
                    .position(|n| n == &value)
                    .map_or(0, |i| i + 1)
            }
            if key == "STREAM_DISPLAY_KEY" {
                self.screen = self
                    .screens
                    .iter()
                    .position(|n| n.0 == value)
                    .map_or(0, |i| i + 1)
            }
        }
    }
    pub fn options(&self) -> Vec<(&'static str, String)> {
        let mut vars = Vec::new();
        for (on, key) in [
            (self.clip, "STREAM_CLIPBOARD"),
            (self.camera, "STREAM_PREVIEW"),
            (self.apps && self.registered, "STREAM_CAMERA_APPS"),
            (self.sound, "STREAM_LOOPBACK"),
            (self.screen != 0, "STREAM_SELECTED_SCREEN"),
        ] {
            if on {
                vars.push((key, "1".into()));
            }
        }
        if self.screen != 0 {
            vars.push((
                "STREAM_DISPLAY_KEY",
                self.screens[self.screen - 1].0.clone(),
            ));
        }
        if self.mic != 0 {
            vars.push(("STREAM_MIC_RETURN", self.outputs[self.mic - 1].clone()));
        }
        vars
    }
    pub fn summary(&self) -> String {
        let mut items = vec![];
        if self.clip {
            items.push("texto ↔")
        }
        if self.camera {
            items.push("webcam")
        }
        if self.apps {
            items.push("OBS Virtual Camera")
        }
        if self.sound {
            items.push("som")
        }
        if self.mic != 0 {
            items.push("voz")
        }
        if self.screen != 0 {
            items.push("tela escolhida")
        }
        if items.is_empty() {
            "Configurar dispositivos".into()
        } else {
            format!("Permitido • {}   →", items.join(", "))
        }
    }
    pub fn render(&self, cx: &mut Context<Lobby>) -> gpui::AnyElement {
        let mic = if self.mic > 0 {
            &self.outputs[self.mic - 1]
        } else if self.outputs.is_empty() {
            "sem saídas"
        } else {
            "desligado"
        };
        let display = if self.screen > 0 {
            &self.screens[self.screen - 1].1
        } else if self.screens.is_empty() {
            "padrão • sem alternativas DXGI"
        } else {
            "padrão"
        };
        let on = |v| if v { "permitir" } else { "desligado" };
        let rows = [
            format!("Texto nos dois sentidos • {}", on(self.clip)),
            format!("Webcam do Mac na janela • {}", on(self.camera)),
            format!("Enviar som do PC • {}", on(self.sound)),
            format!("Reproduzir voz do cliente em • {mic}"),
            format!("Tela • {display}"),
            format!(
                "Webcam em apps via OBS • {}",
                if self.registered {
                    on(self.apps)
                } else {
                    "não registrada"
                }
            ),
        ];
        div().size_full().bg(rgb(0x101720)).text_color(rgb(0xf3f8ff)).flex().flex_col().gap_3().p_6()
        .child(div().text_2xl().child("Dispositivos do host"))
        .child("Acesso pausado. As permissões valem para reconexões do dispositivo autorizado até fechar o launcher ou alterá-las.")
        .children(rows.into_iter().enumerate().map(|(i,label)|div().id(i).cursor_pointer().rounded_md().p_2().bg(rgb(0x243341)).child(label).on_click(cx.listener(move|s,_,_,cx|{
            let d = &mut s.devices;
            match i {
                0 => d.clip = !d.clip,
                1 => d.camera = !d.camera,
                2 => d.sound = !d.sound,
                3 => d.mic = (d.mic + 1) % (d.outputs.len() + 1),
                4 => d.screen = (d.screen + 1) % (d.screens.len() + 1),
                _ => d.apps = d.registered && !d.apps,
            }
            cx.notify()
        }))))
        .child(div().text_sm().child("Clique para alternar. Texto novo pode incluir senhas e substituir o que foi copiado. Para microfone virtual escolha CABLE Input. Com OBS, outros apps do PC podem ler a câmera."))
        .child(div().text_sm().child("Instale os dispositivos com Preparar.cmd e reabra este painel. Escolha a tela virtual ativa na lista de saídas."))
        .child(div().id("apply").cursor_pointer().rounded_md().p_2().bg(rgb(0x246858)).child("Aplicar e ativar acesso").on_click(cx.listener(|s,_,_,cx|{s.devices.editing=false;s.available();cx.notify()})))
        .child(div().id("back").cursor_pointer().child("Voltar com acesso pausado").on_click(cx.listener(|s,_,_,cx|{s.devices.editing=false;cx.notify()}))).into_any_element()
    }
    pub fn poll(&mut self, host: &mut quick::Share, cx: &mut Context<Lobby>) {
        if self.last.is_some_and(|t| t.elapsed().as_secs() >= 2) {
            self.stale.extend(self.preview.take());
            #[cfg(windows)]
            if self.writer.take().is_some() {
                self.notice = Some("Webcam sem quadros. Publicação pausada.");
            }
            self.last = None;
            cx.notify();
        }
        if let Some(token) = &self.token
            && self.active & 1 != 0
            && sequence() != self.sequence
        {
            self.sequence = sequence();
            if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text())
                && (1..=16384).contains(&text.len())
            {
                let _ = host.reply(&format!("{token} 1 {}", B64.encode(text)));
            }
        }
    }
    pub fn event(&mut self, line: &str, cx: &mut Context<Lobby>) -> bool {
        match line.split_whitespace().collect::<Vec<_>>().as_slice() {
            ["extras", mask, token] => {
                self.active = mask.parse::<u8>().unwrap_or_default()
                    & (self.clip as u8
                        | (self.camera as u8) << 1
                        | (u8::from(self.apps && self.registered) << 3));
                self.token = Some(token.to_string());
                if self.active & 1 != 0 {
                    self.sequence = sequence();
                }
            }
            ["extra", "1", data] if self.active & 1 != 0 => {
                if let Ok(bytes) = B64.decode(data)
                    && let Ok(text) = String::from_utf8(bytes)
                {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                    self.sequence = sequence();
                }
            }
            ["extra", "8", data] if self.active & 8 != 0 => {
                if let Ok(bytes) = B64.decode(data)
                    && let Some(rgb) = virtual_camera::decode(&bytes)
                {
                    #[cfg(windows)]
                    {
                        if self.writer.is_none() {
                            self.writer = virtual_camera::obs::Camera::open();
                            if self.writer.is_none() {
                                self.active &= !8;
                                self.notice = Some(
                                    "OBS Virtual Camera ocupada. Pare a câmera no OBS e reconecte.",
                                );
                                cx.notify();
                                return true;
                            }
                            self.notice = Some("Publicando em OBS Virtual Camera");
                            cx.notify();
                        }
                        if let Some(writer) = self.writer.as_mut() {
                            writer.publish(&rgb);
                        }
                    }
                    #[cfg(not(windows))]
                    let _ = rgb;
                    self.last = Some(std::time::Instant::now());
                }
            }
            ["extra", "2", data] if self.active & 2 != 0 => {
                if let Ok(bytes) = B64.decode(data)
                    && let Some(img) = image::RgbaImage::from_raw(160, 90, bytes)
                {
                    self.stale.extend(
                        self.preview
                            .replace(Arc::new(gpui::RenderImage::new([image::Frame::new(img)]))),
                    );
                    self.last = Some(std::time::Instant::now());
                    cx.notify();
                }
            }
            ["available" | "trusted" | "desktop"] => {
                self.clear();
                return false;
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn host_options_are_explicit() {
        assert!(Devices::default().options().is_empty());
        let d = Devices {
            clip: true,
            sound: true,
            camera: false,
            screens: vec![("key".into(), "DXGI".into())],
            screen: 1,
            outputs: vec!["virtual".into()],
            mic: 1,
            ..Default::default()
        };
        let vars = d.options();
        assert_eq!(vars.len(), 5);
        assert!(vars.contains(&("STREAM_DISPLAY_KEY", "key".into())));
        assert!(vars.contains(&("STREAM_MIC_RETURN", "virtual".into())));
        assert!(!vars.iter().any(|(name, _)| *name == "STREAM_PREVIEW"));
    }
}
