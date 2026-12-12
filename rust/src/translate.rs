//! Baidu AI translation, with the same DPAPI envelope and payloads as the .NET client.
use crate::{
    clipboard,
    input::{self, Field},
    prefs, storage,
};
use serde_json::{Value, json};
use std::{
    ffi::c_void,
    ptr,
    time::{Duration, Instant},
};
use windows::{
    Win32::{Foundation::*, Networking::WinHttp::*, UI::WindowsAndMessaging::*},
    core::{Error, HSTRING, Result, w},
};
const ENTROPY: &[u8] = b"OneBox.Translate.Key.v1";
const MAX_IMAGE: usize = 5 * 1024 * 1024;
const MAX_TEXT: usize = 4000;
const TEXT: &str = "/ait/api/aiTextTranslate";
const IMAGE: &str = "/ait/api/picture/translate";

pub enum Source {
    Text(String),
    Image(Vec<u8>),
}
pub struct Output {
    pub text: String,
    pub image: Option<Vec<u8>>,
}
pub type Outcome = std::result::Result<Output, String>;

fn protect(key: &str) -> Result<String> {
    let bytes = storage::protect(key.as_bytes(), ENTROPY)?;
    Ok(format!("DP1:{}", storage::encode(&bytes)?))
}
fn unprotect(stored: &str) -> Result<String> {
    let Some(value) = stored.strip_prefix("DP1:") else {
        return Ok(stored.to_owned());
    };
    let plain = storage::unprotect(&storage::decode(value)?, ENTROPY)?;
    String::from_utf8(plain).map_err(|_| Error::from(E_INVALIDARG))
}
fn pref(key: &str, default: &str) -> String {
    prefs::get(&format!("Translate.{key}"))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default.into())
}
fn key_valid(key: &str) -> bool {
    !key.is_empty() && key.bytes().all(|b| b.is_ascii_graphic())
}
pub fn settings(owner: HWND) -> Result<bool> {
    let (app, instruction) = (pref("AppId", ""), pref("Instruction", ""));
    let (from, to) = (pref("From", "auto"), pref("To", "zh"));
    let fields = [
        Field::text("百度翻译 App ID（可选）", &app),
        Field {
            secret: true,
            ..Field::text("API Key（留空保留已保存的密钥）", "")
        },
        Field::text("源语言代码（自动检测为 auto）", &from),
        Field::text("目标语言代码（如 zh、en、jp）", &to),
        Field {
            lines: 2,
            ..Field::text("翻译指令（可选）", &instruction)
        },
    ];
    let Some(v) = input::ask(owner, "OneBox · 百度翻译", &fields, "保存")? else {
        return Ok(false);
    };
    let key = v[1].trim();
    if !key.is_empty() {
        if !key_valid(key) {
            return Err(Error::new(E_INVALIDARG, "API Key 格式错误"));
        }
        prefs::set("Translate.Key", protect(key)?)?;
    }
    for (name, i) in [("AppId", 0), ("From", 2), ("To", 3), ("Instruction", 4)] {
        prefs::set(&format!("Translate.{name}"), v[i].trim())?;
    }
    Ok(true)
}
pub fn input_text(owner: HWND) -> Result<Option<Source>> {
    let fields = [Field {
        lines: 9,
        ..Field::text("原文（提交至百度翻译）", "")
    }];
    let v = input::ask(owner, "OneBox · 文本翻译", &fields, "翻译")?;
    Ok(v.and_then(|mut v| v.pop())
        .filter(|s| !s.trim().is_empty())
        .map(Source::Text))
}
pub fn show(owner: HWND, result: Outcome) -> Result<()> {
    let output = match result {
        Err(msg) => {
            unsafe {
                MessageBoxW(
                    Some(owner),
                    &HSTRING::from(msg),
                    w!("OneBox · 翻译失败"),
                    MB_ICONWARNING,
                );
            }
            return Ok(());
        }
        Ok(output) => output,
    };
    if let Some(png) = output.image {
        let answer = unsafe {
            MessageBoxW(
                Some(owner),
                w!("是否复制翻译后的图片？选择“否”查看译文。"),
                w!("OneBox · 图片翻译"),
                MB_YESNOCANCEL,
            )
        };
        if answer == IDYES {
            return clipboard::write_png(owner, &png);
        }
        if answer != IDNO || output.text.is_empty() {
            return Ok(());
        }
    }
    let text = output.text.replace("\r\n", "\n").replace('\n', "\r\n");
    let fields = [Field {
        lines: 12,
        ..Field::text("译文", &text)
    }];
    if let Some(v) = input::ask(owner, "OneBox · 百度翻译", &fields, "复制译文")? {
        clipboard::write_text(owner, &v[0])?;
    }
    Ok(())
}

pub struct Client {
    key: String,
    app: String,
    from: String,
    to: String,
    instruction: String,
}
impl Client {
    pub fn load(owner: HWND) -> Result<Option<Self>> {
        let mut stored = pref("Key", "");
        if !unprotect(&stored).is_ok_and(|s| key_valid(&s)) {
            if !settings(owner)? {
                return Ok(None);
            }
            stored = pref("Key", "");
        }
        let key = unprotect(&stored)?;
        if !key_valid(&key) {
            return Err(Error::new(E_INVALIDARG, "请配置百度翻译 API Key"));
        }
        if !stored.starts_with("DP1:")
            && let Ok(encrypted) = protect(&key)
        {
            let _ = prefs::set("Translate.Key", encrypted);
        }
        Ok(Some(Self {
            key,
            app: pref("AppId", ""),
            from: pref("From", "auto"),
            to: pref("To", "zh"),
            instruction: pref("Instruction", ""),
        }))
    }
    pub fn run(&self, source: Source) -> Outcome {
        self.translate(source, |path, payload| {
            post(path, &self.key, payload).map_err(|e| e.message())
        })
    }
    fn translate(
        &self,
        source: Source,
        mut send: impl FnMut(&str, &Value) -> std::result::Result<Value, String>,
    ) -> Outcome {
        let mut data = json!({"from":self.from,"to":self.to});
        if !self.app.is_empty() {
            data["appid"] = json!(self.app)
        }
        match source {
            Source::Text(text) => {
                let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
                if normalized.trim().is_empty() {
                    return Err("请先输入原文".into());
                }
                if !self.instruction.is_empty() {
                    data["instruction"] = json!(self.instruction)
                }
                let chunks = split(&normalized);
                let mut result = String::new();
                for (i, chunk) in chunks.iter().enumerate() {
                    data["q"] = json!(chunk);
                    let part = send(TEXT, &data)
                        .and_then(|v| extract(&v, false))
                        .map_err(|e| {
                            if chunks.len() > 1 {
                                format!("第 {}/{} 段失败，{e}", i + 1, chunks.len())
                            } else {
                                e
                            }
                        })?;
                    result.push_str(&part.text);
                }
                Ok(Output {
                    text: result,
                    image: None,
                })
            }
            Source::Image(bytes) => {
                if bytes.is_empty() || bytes.len() > MAX_IMAGE {
                    return Err("需要大小不超过 5 MB 的图片".into());
                }
                data["content"] = json!(storage::encode(&bytes).map_err(|e| e.message())?);
                data["paste"] = json!(1);
                data["need_intervene"] = json!(0);
                data["view_type"] = json!(0);
                data["model_type"] = json!("nmt");
                extract(&send(IMAGE, &data)?, true)
            }
        }
    }
}

fn split(mut text: &str) -> Vec<&str> {
    let mut chunks = Vec::new();
    while text.len() > MAX_TEXT {
        let end = text.floor_char_boundary(MAX_TEXT);
        let cut = text[..end]
            .char_indices()
            .rev()
            .find(|(_, c)| c.is_whitespace() || "。！？!?.,，；;".contains(*c))
            .map_or(end, |(i, c)| i + c.len_utf8());
        chunks.push(&text[..cut]);
        text = &text[cut..];
    }
    if !text.is_empty() {
        chunks.push(text)
    }
    chunks
}
fn field(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        _ => v.to_string(),
    }
}
fn extract(data: &Value, picture: bool) -> Outcome {
    let code = field(&data["error_code"]);
    if !matches!(code.as_str(), "" | "0" | "52000") {
        return Err(format!("百度翻译 {code} {}", field(&data["error_msg"])));
    }
    let mut image = None;
    let text = if picture {
        if let Some(encoded) = data["paste_img"].as_str().filter(|s| !s.is_empty()) {
            image = Some(storage::decode(encoded).map_err(|_| "无法解码翻译后的图片")?);
        }
        field(&data["dst"])
    } else {
        let mut result = match &data["result"] {
            Value::Array(items) => items
                .iter()
                .filter(|v| !v.is_null())
                .map(field)
                .collect::<Vec<_>>()
                .join("\r\n"),
            other => field(other),
        };
        if result.is_empty()
            && let Some(items) = data["trans_result"].as_array()
        {
            result = items
                .iter()
                .filter_map(|v| v["dst"].as_str())
                .collect::<Vec<_>>()
                .join("\r\n")
        }
        result
    };
    if text.is_empty() && image.is_none() {
        return Err("服务未返回翻译结果".into());
    }
    Ok(Output { text, image })
}

struct Http(*mut c_void);
impl Http {
    fn new(handle: *mut c_void) -> Result<Self> {
        if handle.is_null() {
            Err(Error::from_thread())
        } else {
            Ok(Self(handle))
        }
    }
}
impl Drop for Http {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}
fn post(path: &str, key: &str, payload: &Value) -> Result<Value> {
    if !key_valid(key) {
        return Err(Error::from(E_INVALIDARG));
    }
    let timeout = if path == IMAGE { 30000 } else { 15000 };
    let deadline = Instant::now() + Duration::from_millis(timeout as u64);
    let data = payload.to_string();
    let headers:Vec<_>=format!("Authorization: Bearer {key}\r\nAccept: application/json\r\nContent-Type: application/json\r\n").encode_utf16().collect();
    unsafe {
        let session = Http::new(WinHttpOpen(
            &HSTRING::from(concat!("OneBox/", env!("CARGO_PKG_VERSION"))),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            None,
            None,
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 5000, 5000, timeout, timeout)?;
        let conn = Http::new(WinHttpConnect(session.0, w!("fanyi-api.baidu.com"), 443, 0))?;
        let req = Http::new(WinHttpOpenRequest(
            conn.0,
            w!("POST"),
            &HSTRING::from(path),
            None,
            None,
            ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        // Never forward user credentials or text to another host.
        WinHttpSetOption(
            Some(req.0),
            WINHTTP_OPTION_DISABLE_FEATURE,
            Some(&WINHTTP_DISABLE_REDIRECTS.to_ne_bytes()),
        )?;
        WinHttpSendRequest(
            req.0,
            Some(&headers),
            Some(data.as_ptr().cast()),
            data.len() as u32,
            data.len() as u32,
            0,
        )?;
        WinHttpReceiveResponse(req.0, ptr::null_mut())?;
        let mut code = 0u32;
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            None,
            Some((&raw mut code).cast()),
            &mut 4,
            ptr::null_mut(),
        )?;
        if !(200..300).contains(&code) {
            return Err(Error::new(E_FAIL, format!("百度翻译请求失败 HTTP {code}")));
        }
        let mut buf = [0u8; 16384];
        let mut response = Vec::new();
        loop {
            if Instant::now() >= deadline {
                return Err(Error::new(E_FAIL, "翻译超时"));
            }
            let mut count = 0;
            WinHttpReadData(req.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut count)?;
            if count == 0 {
                break;
            }
            response.extend_from_slice(&buf[..count as usize]);
            if response.len() > 24 * 1024 * 1024 {
                return Err(Error::new(E_FAIL, "服务响应过大"));
            }
        }
        serde_json::from_slice(&response).map_err(|_| Error::new(E_FAIL, "服务响应格式无效"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn client() -> Client {
        Client {
            app: "demo".into(),
            key: "test".into(),
            instruction: "formal".into(),
            from: "auto".into(),
            to: "zh".into(),
        }
    }
    #[test]
    fn credentials_keep_legacy_and_detect_corruption() {
        assert_eq!(unprotect("old").unwrap(), "old");
        let blob = protect("private").unwrap();
        assert!(blob.starts_with("DP1:"));
        assert_eq!(unprotect(&blob).unwrap(), "private");
        assert!(unprotect("DP1:invalid!").is_err());
        assert!(!key_valid("a\r\nb"));
    }
    #[test]
    fn unicode_chunks_roundtrip_without_extra_breaks() {
        let input = format!(
            "abc\r\n{}。{}\r尾巴",
            "😀中文".repeat(1337),
            "x".repeat(5000)
        );
        let mut count = 0;
        let out = client()
            .translate(Source::Text(input.clone()), |path, v| {
                assert_eq!(path, TEXT);
                assert_eq!(v["instruction"], "formal");
                assert!(v["q"].as_str().unwrap().len() <= MAX_TEXT);
                assert!(v.get("key").is_none());
                count += 1;
                Ok(json!({"result":v["q"]}))
            })
            .unwrap();
        assert!(count > 4);
        assert_eq!(out.text, input.replace("\r\n", "\n").replace('\r', "\n"))
    }
    #[test]
    fn response_variations() {
        assert_eq!(
            extract(
                &json!({"error_code":52000,"result":["甲",null,"乙"]}),
                false
            )
            .unwrap()
            .text,
            "甲\r\n乙"
        );
        assert_eq!(
            extract(&json!({"trans_result":[{"dst":"a"},{"dst":"b"}]}), false)
                .unwrap()
                .text,
            "a\r\nb"
        );
        assert!(extract(&json!({"error_code":123,"result":"x"}), false).is_err());
        assert!(extract(&json!({}), false).is_err());
    }
    #[test]
    fn picture_translation_bounds_and_payload() {
        let out = client()
            .translate(Source::Image(vec![1, 2, 3]), |path, data| {
                assert_eq!(path, IMAGE);
                assert_eq!(data["content"], "AQID");
                assert_eq!(data["paste"], 1);
                assert_eq!(data["appid"], "demo");
                assert!(data.get("instruction").is_none());
                Ok(json!({"dst":"你好","paste_img":"AQID"}))
            })
            .unwrap();
        assert_eq!(out.image.unwrap(), vec![1, 2, 3]);
        assert!(
            client()
                .translate(Source::Image(vec![0; MAX_IMAGE + 1]), |_, _| panic!())
                .is_err()
        );
    }
}
