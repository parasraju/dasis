use std::{
    cell::{Cell, RefCell},
    net::{IpAddr, Ipv4Addr, UdpSocket},
    path::PathBuf,
    rc::Rc,
    time::Instant,
};

use native_windows_gui as nwg;
use qrcode::{Color, QrCode};

use crate::share::{Session, SharedFile, format_size};

mod fields;
mod native;

const IDLE: &str = "Connect both devices to the same Wi-Fi.";
const WINDOW_WIDTH: i32 = 800;
const QR_X: i32 = 535;
const QR_Y: i32 = 140;
const QR_SIDE: usize = 220;

#[derive(Default)]
struct Desktop {
    window: nwg::Window,
    heading_font: nwg::Font,
    medium: nwg::Font,
    heading: nwg::Label,
    count: nwg::Label,
    network_label: nwg::Label,
    mascot: nwg::ImageFrame,
    mascot_icon: nwg::Icon,
    logo: nwg::ImageFrame,
    brand_icon: nwg::Icon,
    empty: nwg::Button,
    list: nwg::ListBox<String>,
    add: nwg::Button,
    remove: nwg::Button,
    network: nwg::ComboBox<String>,
    refresh: nwg::Button,
    toggle: nwg::Button,
    qr: nwg::ImageFrame,
    qr_ready: Cell<bool>,
    link: nwg::TextInput,
    copy: nwg::Button,
    status: nwg::Label,
    qr_reveal: Cell<Option<Instant>>,
    files: RefCell<Vec<SharedFile>>,
    session: RefCell<Option<Session>>,
}

pub fn run() -> Result<(), nwg::NwgError> {
    nwg::init()?;
    let mut body_font = nwg::Font::default();
    nwg::Font::builder()
        .family("Segoe UI")
        .size_absolute(15)
        .weight(400)
        .build(&mut body_font)?;
    nwg::Font::set_global_default(Some(body_font));
    let app = Rc::new(Desktop::build()?);
    let dimensions = native::client_size(&app.window);
    let background = load_bitmap(include_bytes!("../assets/background.jpg"), dimensions)?;
    let panel = load_bitmap(include_bytes!("../assets/panel.png"), dimensions)?.copy_as_icon();
    let theme = native::paint_window(&app, &background, &panel)?;
    app.refresh_network();
    app.update_controls();
    let weak = Rc::downgrade(&app);
    let handler = nwg::full_bind_event_handler(&app.window.handle, move |event, data, handle| {
        if let Some(app) = weak.upgrade() {
            app.on_event(event, data, handle);
        }
    });
    app.window.set_visible(true);
    nwg::dispatch_thread_events();
    nwg::unbind_event_handler(&handler);
    for handler in theme {
        let _ = nwg::unbind_raw_event_handler(&handler);
    }
    Ok(())
}

impl Desktop {
    fn build() -> Result<Self, nwg::NwgError> {
        let mut ui = Self::default();
        nwg::Window::builder()
            .title("Dasis")
            .size((WINDOW_WIDTH, 500))
            .center(true)
            .flags(nwg::WindowFlags::WINDOW | nwg::WindowFlags::MINIMIZE_BOX)
            .accept_files(true)
            .build(&mut ui.window)?;

        let (width, _) = native::client_size(&ui.window);
        let logo_side = 34 * width / WINDOW_WIDTH as u32;
        ui.brand_icon = load_bitmap(include_bytes!("../assets/logo.png"), (logo_side, logo_side))?
            .copy_as_icon();
        ui.window.set_icon(Some(&ui.brand_icon));
        nwg::ImageFrame::builder()
            .parent(&ui.window)
            .position((58, 52))
            .size((34, 34))
            .icon(Some(&ui.brand_icon))
            .build(&mut ui.logo)?;

        let side = 260 * width / WINDOW_WIDTH as u32;
        ui.mascot_icon =
            load_bitmap(include_bytes!("../assets/mascot.png"), (side, side))?.copy_as_icon();
        nwg::ImageFrame::builder()
            .parent(&ui.window)
            .position((515, 110))
            .size((260, 260))
            .icon(Some(&ui.mascot_icon))
            .build(&mut ui.mascot)?;

        nwg::Font::builder()
            .family("Segoe UI Variable Display")
            .size_absolute(28)
            .weight(650)
            .build(&mut ui.heading_font)?;

        nwg::Font::builder()
            .family("Segoe UI")
            .size_absolute(15)
            .weight(600)
            .build(&mut ui.medium)?;
        nwg::Label::builder()
            .text("Dasis")
            .font(Some(&ui.heading_font))
            .position((104, 52))
            .size((158, 34))
            .v_align(nwg::VTextAlign::Center)
            .parent(&ui.window)
            .build(&mut ui.heading)?;
        nwg::Label::builder()
            .parent(&ui.window)
            .font(Some(&ui.medium))
            .position((346, 65))
            .size((120, 22))
            .h_align(nwg::HTextAlign::Center)
            .v_align(nwg::VTextAlign::Center)
            .build(&mut ui.count)?;
        nwg::Label::builder()
            .text("Local address")
            .position((57, 332))
            .size((190, 26))
            .parent(&ui.window)
            .build(&mut ui.network_label)?;

        nwg::Button::builder()
            .font(Some(&ui.medium))
            .text("Drop files here or click to browse")
            .parent(&ui.window)
            .position((56, 120))
            .size((410, 124))
            .build(&mut ui.empty)?;
        nwg::ListBox::builder()
            .parent(&ui.window)
            .position((70, 133))
            .size((382, 98))
            .build(&mut ui.list)?;
        nwg::Button::builder()
            .font(Some(&ui.medium))
            .parent(&ui.window)
            .text("+  Add files")
            .position((56, 256))
            .size((124, 46))
            .build(&mut ui.add)?;
        nwg::Button::builder()
            .font(Some(&ui.medium))
            .parent(&ui.window)
            .text("Remove")
            .position((190, 256))
            .size((108, 46))
            .build(&mut ui.remove)?;
        nwg::ComboBox::builder()
            .parent(&ui.window)
            .position((61, 362))
            .size((278, 160))
            .build(&mut ui.network)?;
        nwg::Button::builder()
            .font(Some(&ui.medium))
            .parent(&ui.window)
            .text("Refresh")
            .position((354, 358))
            .size((112, 42))
            .build(&mut ui.refresh)?;
        nwg::Button::builder()
            .font(Some(&ui.medium))
            .parent(&ui.window)
            .text("Start sharing")
            .position((314, 256))
            .size((152, 46))
            .build(&mut ui.toggle)?;
        nwg::ImageFrame::builder()
            .parent(&ui.window)
            .position((QR_X, QR_Y))
            .size((QR_SIDE as i32, QR_SIDE as i32))
            .background_color(Some([255; 3]))
            .build(&mut ui.qr)?;
        nwg::TextInput::builder()
            .parent(&ui.window)
            .readonly(true)
            .background_color(Some(fields::FIELD))
            .position((69, 367))
            .size((262, 24))
            .build(&mut ui.link)?;
        nwg::Button::builder()
            .font(Some(&ui.medium))
            .parent(&ui.window)
            .text("Copy link")
            .position((354, 358))
            .size((112, 42))
            .build(&mut ui.copy)?;
        nwg::Label::builder()
            .parent(&ui.window)
            .text(IDLE)
            .position((56, 415))
            .size((410, 40))
            .build(&mut ui.status)?;

        Ok(ui)
    }

    fn on_event(&self, event: nwg::Event, data: nwg::EventData, handle: nwg::ControlHandle) {
        match event {
            nwg::Event::OnWindowClose if handle == self.window.handle => {
                self.stop();
                nwg::stop_thread_dispatch();
            }
            nwg::Event::OnFileDrop if self.session.borrow().is_none() => {
                self.add_files(data.on_file_drop().files().into_iter().map(PathBuf::from));
            }
            nwg::Event::OnListBoxSelect | nwg::Event::OnComboxBoxSelection => {
                self.update_controls()
            }
            nwg::Event::OnButtonClick
                if handle == self.add.handle || handle == self.empty.handle =>
            {
                match native::select_files(&self.window) {
                    Ok(files) if !files.is_empty() => self.add_files(files.into_iter()),
                    Ok(_) => {}
                    Err(code) => self
                        .status
                        .set_text(&format!("Could not open the file picker (0x{code:X}).")),
                }
            }
            nwg::Event::OnButtonClick if handle == self.remove.handle => {
                if let Some(index) = self.list.selection() {
                    self.files.borrow_mut().remove(index);
                    self.update_files();
                }
            }
            nwg::Event::OnButtonClick if handle == self.refresh.handle => self.refresh_network(),
            nwg::Event::OnButtonClick if handle == self.toggle.handle => {
                if self.session.borrow().is_some() {
                    self.stop();
                } else {
                    self.start();
                }
            }
            nwg::Event::OnButtonClick if handle == self.copy.handle => {
                if let Some(session) = self.session.borrow().as_ref() {
                    nwg::Clipboard::set_data_text(&self.window, &session.url);
                    self.status.set_text("Link copied.");
                }
            }
            nwg::Event::OnTimerTick if Some(handle) == native::qr_timer_handle(&self.window) => {
                self.animate_qr()
            }
            _ => {}
        }
    }

    fn refresh_network(&self) {
        let previous = self.network.selection_string();
        let preferred = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
            .ok()
            .and_then(|socket| {
                socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
                Some(socket.local_addr().ok()?.ip().to_string())
            });
        let mut addresses: Vec<_> = if_addrs::get_if_addrs()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|interface| match interface.ip() {
                IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip.to_string()),
                _ => None,
            })
            .collect();
        addresses.sort_unstable();
        addresses.dedup();
        let selection = previous.or(preferred);
        let index = addresses
            .iter()
            .position(|address| Some(address) == selection.as_ref())
            .unwrap_or(0);
        let available = !addresses.is_empty();
        self.network.set_collection(addresses);
        self.network.set_selection(available.then_some(index));
        self.status.set_text(if available {
            IDLE
        } else {
            "Connect to Wi-Fi, then click Refresh."
        });
        self.update_controls();
    }

    fn add_files(&self, paths: impl Iterator<Item = PathBuf>) {
        let mut files = self.files.borrow_mut();
        let mut skipped = 0;
        for path in paths {
            match SharedFile::new(path) {
                Ok(file) if !files.iter().any(|current| current.path == file.path) => {
                    files.push(file)
                }
                Ok(_) => {}
                Err(_) => skipped += 1,
            }
        }
        drop(files);
        self.update_files();
        if skipped > 0 {
            self.status.set_text("Some files couldn’t be opened.");
        }
    }

    fn update_files(&self) {
        let rows = self
            .files
            .borrow()
            .iter()
            .map(|file| format!("{}   ({})", file.name, format_size(file.size)))
            .collect();
        self.list.set_collection(rows);
        if self.network.selection().is_some() {
            self.status.set_text(IDLE);
        }
        self.update_controls();
    }

    fn update_controls(&self) {
        let active = self.session.borrow().is_some();
        self.add.set_enabled(!active);
        self.remove
            .set_enabled(!active && self.list.selection().is_some());
        self.network.set_visible(!active);
        self.refresh.set_visible(!active);
        self.network_label.set_text(if active {
            "Session link"
        } else {
            "Local address"
        });
        self.mascot.set_visible(!self.qr_ready.get());
        self.copy.set_enabled(active);

        let count = self.files.borrow().len();
        self.count.set_text(&format!(
            "{count} {}",
            if count == 1 { "file" } else { "files" }
        ));
        self.empty.set_visible(count == 0);
        self.list.set_visible(count != 0);
        self.qr.set_visible(self.qr_ready.get());
        self.link.set_visible(active);
        self.copy.set_visible(active);
        self.toggle
            .set_enabled(active || (count != 0 && self.network.selection().is_some()));
    }

    fn start(&self) {
        let Some(ip) = self
            .network
            .selection_string()
            .and_then(|value| value.parse().ok())
        else {
            return;
        };
        match Session::start(ip, self.files.borrow().clone()) {
            Ok(session) => {
                let side =
                    QR_SIDE * native::client_size(&self.window).0 as usize / WINDOW_WIDTH as usize;
                let qr_ready = qr_bitmap(&session.url, side)
                    .map(|bitmap| {
                        self.qr.set_bitmap(Some(&bitmap));
                        // ImageFrame releases this handle when the image is cleared.
                        std::mem::forget(bitmap);
                    })
                    .is_ok();
                self.qr_ready.set(qr_ready);
                self.status.set_text(if qr_ready {
                    "Scan the QR code with your iPhone camera."
                } else {
                    "Copy the link to your iPhone."
                });
                self.link.set_text(&session.url);
                self.session.replace(Some(session));
                self.toggle.set_text("Stop sharing");
                if qr_ready && native::motion_allowed() && native::start_qr_timer(&self.window) {
                    self.qr.set_position(QR_X, QR_Y + 10);
                    self.qr_reveal.set(Some(Instant::now()));
                }
                self.update_controls();
            }
            Err(error) => self
                .status
                .set_text(&format!("Could not start sharing: {error}")),
        }
    }

    fn stop(&self) {
        drop(self.session.take());
        native::stop_qr_timer(&self.window);
        self.qr_reveal.set(None);
        self.qr.set_position(QR_X, QR_Y);
        self.qr_ready.set(false);
        self.qr.set_bitmap(None);
        self.link.set_text("");
        self.toggle.set_text("Start sharing");
        self.status.set_text("Sharing stopped.");
        self.update_controls();
    }

    fn animate_qr(&self) {
        let Some(started) = self.qr_reveal.get() else {
            return;
        };
        let progress = (started.elapsed().as_secs_f64() / 0.22).min(1.0);
        let offset = (10.0 * (1.0 - progress).powi(3)).round() as i32;
        self.qr.set_position(QR_X, QR_Y + offset);
        if progress >= 1.0 {
            native::stop_qr_timer(&self.window);
            self.qr_reveal.set(None);
        }
    }
}

fn load_bitmap(bytes: &[u8], (width, height): (u32, u32)) -> Result<nwg::Bitmap, nwg::NwgError> {
    let decoder = nwg::ImageDecoder::new()?;
    let source = decoder.from_stream(bytes)?;
    let frame = source.frame(0)?;
    decoder.resize_image(&frame, [width, height])?.as_bitmap()
}

fn qr_bitmap(url: &str, side: usize) -> Result<nwg::Bitmap, Box<dyn std::error::Error>> {
    let code = QrCode::new(url)?;
    let modules = code.width();
    let scale = side / (modules + 8);
    let margin = (side - modules * scale) / 2;
    let stride = (side * 3).next_multiple_of(4);
    let mut bmp = vec![255; 54 + stride * side];
    bmp[..54].fill(0);
    bmp[..2].copy_from_slice(b"BM");
    let file_size = bmp.len() as u32;
    bmp[2..6].copy_from_slice(&file_size.to_le_bytes());
    bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
    bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
    bmp[18..22].copy_from_slice(&(side as i32).to_le_bytes());
    bmp[22..26].copy_from_slice(&(-(side as i32)).to_le_bytes());
    bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
    bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
    for y in 0..modules {
        for x in 0..modules {
            if code[(x, y)] == Color::Dark {
                for pixel_y in margin + y * scale..margin + (y + 1) * scale {
                    let start = 54 + pixel_y * stride + 3 * (margin + x * scale);
                    bmp[start..start + 3 * scale].fill(0);
                }
            }
        }
    }
    Ok(nwg::Bitmap::from_bin(&bmp)?)
}
