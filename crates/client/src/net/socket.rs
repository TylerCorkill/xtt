//! Thin web-sys WebSocket wrapper: callbacks only enqueue events; all logic is in the engine.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{BinaryType, CloseEvent, Event, MessageEvent, WebSocket};

pub enum SockEvent {
    Open,
    Message(Vec<u8>),
    Closed(u16),
}

pub struct Socket {
    ws: WebSocket,
    pub inbox: Rc<RefCell<VecDeque<SockEvent>>>,
    _on_open: Closure<dyn FnMut(Event)>,
    _on_message: Closure<dyn FnMut(MessageEvent)>,
    _on_close: Closure<dyn FnMut(CloseEvent)>,
    _on_error: Closure<dyn FnMut(Event)>,
}

impl Socket {
    pub fn open(url: &str) -> Result<Self, JsValue> {
        let ws = WebSocket::new(url)?;
        ws.set_binary_type(BinaryType::Arraybuffer);
        let inbox: Rc<RefCell<VecDeque<SockEvent>>> = Rc::default();

        let q = inbox.clone();
        let on_open = Closure::<dyn FnMut(Event)>::new(move |_| q.borrow_mut().push_back(SockEvent::Open));
        let q = inbox.clone();
        let on_message = Closure::<dyn FnMut(MessageEvent)>::new(move |e: MessageEvent| {
            if let Ok(buf) = e.data().dyn_into::<js_sys::ArrayBuffer>() {
                q.borrow_mut().push_back(SockEvent::Message(js_sys::Uint8Array::new(&buf).to_vec()));
            }
        });
        let q = inbox.clone();
        let on_close = Closure::<dyn FnMut(CloseEvent)>::new(move |e: CloseEvent| {
            q.borrow_mut().push_back(SockEvent::Closed(e.code()))
        });
        // An `error` is always followed by `close`; nothing to do but log.
        let on_error = Closure::<dyn FnMut(Event)>::new(move |_| {
            web_sys::console::warn_1(&"xtt: websocket error".into());
        });
        ws.set_onopen(Some(on_open.as_ref().unchecked_ref()));
        ws.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        ws.set_onclose(Some(on_close.as_ref().unchecked_ref()));
        ws.set_onerror(Some(on_error.as_ref().unchecked_ref()));
        Ok(Self { ws, inbox, _on_open: on_open, _on_message: on_message, _on_close: on_close, _on_error: on_error })
    }

    pub fn send(&self, bytes: &[u8]) -> Result<(), JsValue> {
        self.ws.send_with_u8_array(bytes)
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        // Detach handlers before the closures are freed, then close.
        self.ws.set_onopen(None);
        self.ws.set_onmessage(None);
        self.ws.set_onclose(None);
        self.ws.set_onerror(None);
        let _ = self.ws.close();
    }
}
