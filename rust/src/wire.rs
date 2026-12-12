//! Wire format shared with OneBox.Contracts.IpcFraming. The service uses byte
//! mode and a little-endian length, including on the hardware helper's stdio.
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{self, Error, ErrorKind, Read, Write};

pub const VERSION: i32 = 1;
pub const LIMIT: usize = 256 * 1024;
pub const CLEAN: i32 = 1;
pub const SUBSCRIBE: i32 = 2;
pub const SNAPSHOT: i32 = 3;
pub const MEMORY_LISTS: i32 = 5;

fn invalid(msg: &str) -> Error {
    Error::new(ErrorKind::InvalidData, msg.to_owned())
}

pub fn encode(value: &impl Serialize) -> io::Result<Vec<u8>> {
    let mut frame = vec![0; 4];
    serde_json::to_writer(&mut frame, value)?;
    let length = frame.len() - 4;
    if !(1..=LIMIT).contains(&length) {
        return Err(invalid("消息长度超限"));
    }
    frame[..4].copy_from_slice(&(length as u32).to_le_bytes());
    Ok(frame)
}

pub fn read<T: DeserializeOwned>(mut stream: impl Read) -> io::Result<T> {
    let mut header = [0; 4];
    stream.read_exact(&mut header)?;
    let length = u32::from_le_bytes(header) as usize;
    if !(1..=LIMIT).contains(&length) {
        return Err(invalid("无效的消息长度"));
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body)?;
    Ok(serde_json::from_slice(&body)?)
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request<T> {
    pub version: i32,
    pub request_id: String,
    pub command: i32,
    pub payload: T,
}

impl<T: Serialize> Request<T> {
    pub fn send(&self, mut pipe: impl Write) -> io::Result<()> {
        pipe.write_all(&encode(self)?)?;
        pipe.flush()
    }

    pub fn receive<R: DeserializeOwned>(&self, pipe: impl Read) -> io::Result<R> {
        let response: Response<R> = read(pipe)?;
        let expected = if self.command == SUBSCRIBE && response.success {
            SNAPSHOT
        } else {
            self.command
        };
        if response.version != VERSION
            || response.command != expected
            || !response.request_id.eq_ignore_ascii_case(&self.request_id)
        {
            return Err(invalid("服务响应与请求不匹配"));
        }
        if !response.success {
            return Err(Error::other(
                response
                    .error_message
                    .unwrap_or_else(|| "服务拒绝请求".into()),
            ));
        }
        response.result.ok_or_else(|| invalid("服务响应缺少结果"))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Response<R> {
    version: i32,
    request_id: String,
    command: i32,
    success: bool,
    error_message: Option<String>,
    result: Option<R>,
}

#[derive(Deserialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    #[serde(default)]
    pub sensors: Vec<Sensor>,
    pub ready: bool,
    #[serde(default)]
    pub selection_applied: bool,
    #[serde(default)]
    pub catalog_included: bool,
    pub cpu_temperature: Option<f32>,
    pub gpu_temperature: Option<f32>,
    #[serde(default)]
    pub metrics: Vec<Metric>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Sensor {
    pub hardware_name: String,
    pub sensor_type: String,
    pub sensor_name: String,
}

#[derive(Deserialize, Debug)]
pub struct Metric {
    #[serde(default)]
    pub icon: Option<String>,
    pub name: String,
    pub value: Option<f32>,
    pub unit: String,
    pub key: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryLists {
    pub standby_bytes: u64,
    pub modified_bytes: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanResult {
    pub freed_bytes: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const ID: &str = "d54b3f81-a309-4aad-9b8a-46c7fa13ae76";
    #[test]
    fn byte_length_and_unicode() {
        let value = Request {
            version: VERSION,
            request_id: ID.to_owned(),
            command: SUBSCRIBE,
            payload: json!({"name":"风扇"}),
        };
        let mut data = vec![];
        value.send(&mut data).unwrap();
        assert_eq!(
            u32::from_le_bytes(data[..4].try_into().unwrap()) as usize,
            data.len() - 4
        );
        let body: serde_json::Value = read(data.as_slice()).unwrap();
        assert_eq!(body["requestId"], ID);
        assert_eq!(body["payload"]["name"], "风扇");
    }
    #[test]
    fn rejects_negative_oversize_truncated_and_bad_json() {
        for length in [0i32, -1, (LIMIT + 1) as i32, 80] {
            assert!(read::<serde_json::Value>(length.to_le_bytes().as_slice()).is_err());
        }
        assert!(read::<serde_json::Value>(&b"\x01\0\0\0{"[..]).is_err());
        assert!(encode(&"a".repeat(LIMIT)).is_err());
    }
    #[test]
    fn subscription_requires_matching_snapshot() {
        let req = Request {
            version: VERSION,
            request_id: ID.into(),
            command: SUBSCRIBE,
            payload: (),
        };
        let good = json!({"version":1,"requestId":ID,"command":3,"success":true,
            "result":{"ready":true,"cpuTemperature":55.5,"gpuTemperature":null}});
        let reply = |obj| req.receive::<Snapshot>(encode(&obj).unwrap().as_slice());
        let reading = reply(good.clone()).unwrap();
        assert_eq!(reading.cpu_temperature, Some(55.5));
        assert_eq!(reading.gpu_temperature, None);
        for (field, bad) in [
            ("version", json!(2)),
            ("requestId", json!("other")),
            ("success", json!(false)),
            ("result", json!(null)),
            ("command", json!(2)),
        ] {
            let mut obj = good.clone();
            obj[field] = bad;
            assert!(reply(obj).is_err());
        }
    }
}
