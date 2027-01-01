use crate::event::Msg;
use rio_backend::event::WindowSize;
use rio_backend::performer::PtySender;
use std::borrow::Cow;

pub struct Messenger {
    pub channel: PtySender,
}

impl Messenger {
    pub fn new(channel: impl Into<PtySender>) -> Messenger {
        Messenger {
            channel: channel.into(),
        }
    }

    /// For what the terminal sends by itself, such as the answer to a
    /// program's query. Use `send_write` for anything the user did.
    #[inline]
    pub fn send_reply<B: Into<Cow<'static, [u8]>>>(&self, bytes: B) {
        let bytes = bytes.into();
        if !bytes.is_empty() {
            let _ = self.channel.send(Msg::Reply(bytes));
        }
    }

    #[inline]
    pub fn send_write<B: Into<Cow<'static, [u8]>>>(&self, bytes: B) {
        let bytes = bytes.into();
        // terminal hangs if we send 0 bytes through.
        if bytes.is_empty() {
            return;
        }

        let _ = self.channel.send(Msg::Input(bytes));
    }

    #[inline]
    pub fn send_resize(&self, new_size: WindowSize) -> Result<&str, String> {
        match self.channel.send(Msg::Resize(new_size)) {
            Ok(..) => Ok("Resized"),
            Err(..) => Err("Error sending message".to_string()),
        }
    }
}
