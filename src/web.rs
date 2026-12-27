//! The web version, also inside the Android app.

use crate::{motion, player, source as page, ui::{App, Device, Phone}};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/web/bridge.js")]
extern "C" {
    pub fn less_motion() -> bool;
    fn get_setting(key: &str) -> Option<String>;
    fn set_setting(key: &str, value: &str);
    fn is_tv() -> bool;
    fn is_app() -> bool;
    fn secure() -> bool;
    fn page_add() -> Option<String>;
    pub fn can_back(on: bool);
    pub fn net_start(url: &str) -> u32;
    pub fn net_take(id: u32) -> Option<Vec<u8>>;
    pub fn net_end(id: u32) -> Option<String>;
    pub fn net_stop(id: u32);
    pub fn tv_play(url: &str, agent: &str);
    pub fn tv_stop();
    pub fn tv_volume(v: f32);
    pub fn tv_state() -> String;
    pub fn tv_place(x: f32, y: f32, w: f32, h: f32);
    fn serve(port: u16, code: &str, page: &str, sent: &str) -> String;
    fn served() -> Option<String>;
    fn serve_stop();
}
#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_name = hexatvReady)]
    fn ready();
    #[wasm_bindgen(js_name = hexatvFailed)]
    fn failed(why: &str);
}

struct Page(String);
impl Phone for Page {
    fn address(&self) -> Result<String, String> {
        match self.0.strip_prefix('!') {
            Some(e) => Err(e.into()),
            None => Ok(self.0.clone()),
        }
    }
    fn take(&mut self) -> Option<String> {
        served()
    }
}
impl Drop for Page {
    fn drop(&mut self) {
        serve_stop();
    }
}

pub fn start() {
    motion::detect();
    wasm_bindgen_futures::spawn_local(async {
        let canvas = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id("app"))
            .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok())
            .expect("the page has a canvas");
        let make = |cc: &eframe::CreationContext| {
            let write = Box::new(|t: &str| set_setting("hexatv", t));
            let phone = is_app().then(|| {
                Box::new(|_: &eframe::egui::Context, code: &str| {
                    Box::new(Page(serve(page::PORT, code, page::PAGE, &page::PAGE.replace("<!--MARK-->", page::SENT)))) as Box<dyn Phone>
                }) as Box<dyn Fn(&eframe::egui::Context, &str) -> Box<dyn Phone>>
            });
            let device = Device { tv: is_tv(), phone, secure: secure(), add: page_add() };
            Ok(Box::new(App::new(&cc.egui_ctx, get_setting("hexatv").as_deref(), Some(write), player::new(&cc.egui_ctx), device)) as Box<dyn eframe::App>)
        };
        match eframe::WebRunner::new().start(canvas, eframe::WebOptions::default(), Box::new(make)).await {
            Ok(()) => ready(),
            Err(e) => {
                web_sys::console::error_1(&e);
                failed("HexaTV cannot draw here. It needs WebGL; turn on hardware acceleration in the browser's settings.");
            }
        }
    });
}
