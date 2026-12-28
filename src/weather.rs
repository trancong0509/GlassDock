use crate::config::{weather_cache_path, WeatherConfig};
use chrono::{Local, Timelike};
use serde::{Deserialize, Serialize};
use std::fs;
use windows::core::PCWSTR;
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HourlyForecast {
    pub label: String,
    pub temp: i32,
    pub icon: String,
    pub code: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeatherData {
    pub city: String,
    pub latitude: f64,
    pub longitude: f64,
    pub temp: i32,
    pub high: i32,
    pub low: i32,
    pub unit: String,
    pub condition: String,
    pub icon: String,
    pub is_day: bool,
    pub hourly: Vec<HourlyForecast>,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CitySearchResult {
    pub name: String,
    pub country: String,
    pub admin1: String,
    pub latitude: f64,
    pub longitude: f64,
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Native Windows WinHTTP GET returning parsed JSON (zero external TLS / C compiler deps)
fn winhttp_get_json(url: &str) -> Option<serde_json::Value> {
    let (is_https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return None;
    };

    let (host_port, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let (host, port) = match host_port.split_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().unwrap_or(if is_https { 443 } else { 80 })),
        None => (host_port, if is_https { 443 } else { 80 }),
    };

    unsafe {
        let ua = to_wide("GlassDock/1.0");
        let h_session = WinHttpOpen(
            PCWSTR(ua.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h_session.is_null() {
            return None;
        }
        let _ = WinHttpSetTimeouts(h_session, 4000, 4000, 4000, 6000);

        let w_host = to_wide(host);
        let h_connect = WinHttpConnect(h_session, PCWSTR(w_host.as_ptr()), port, 0);
        if h_connect.is_null() {
            let _ = WinHttpCloseHandle(h_session);
            return None;
        }

        let w_verb = to_wide("GET");
        let w_path = to_wide(path);
        let flags = if is_https { WINHTTP_FLAG_SECURE } else { Default::default() };
        let h_request = WinHttpOpenRequest(
            h_connect,
            PCWSTR(w_verb.as_ptr()),
            PCWSTR(w_path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if h_request.is_null() {
            let _ = WinHttpCloseHandle(h_connect);
            let _ = WinHttpCloseHandle(h_session);
            return None;
        }

        let mut body = Vec::new();
        let sent = WinHttpSendRequest(
            h_request,
            None,
            None,
            0,
            0,
            0,
        );
        if sent.is_ok() && WinHttpReceiveResponse(h_request, std::ptr::null_mut()).is_ok() {
            loop {
                let mut avail: u32 = 0;
                if WinHttpQueryDataAvailable(h_request, &mut avail).is_err() || avail == 0 {
                    break;
                }
                let mut chunk = vec![0u8; avail as usize];
                let mut read: u32 = 0;
                if WinHttpReadData(
                    h_request,
                    chunk.as_mut_ptr() as *mut _,
                    avail,
                    &mut read,
                )
                .is_err()
                    || read == 0
                {
                    break;
                }
                body.extend_from_slice(&chunk[..read as usize]);
                if body.len() > 2 * 1024 * 1024 {
                    break;
                }
            }
        }

        let _ = WinHttpCloseHandle(h_request);
        let _ = WinHttpCloseHandle(h_connect);
        let _ = WinHttpCloseHandle(h_session);

        serde_json::from_slice(&body).ok()
    }
}

pub fn load_cached_weather() -> Option<WeatherData> {
    let content = fs::read_to_string(weather_cache_path()).ok()?;
    serde_json::from_str(&content).ok()
}

fn save_cached_weather(data: &WeatherData) {
    if let Ok(json) = serde_json::to_string_pretty(data) {
        let _ = fs::write(weather_cache_path(), json);
    }
}

pub fn fallback_weather(city: &str, unit: &str) -> WeatherData {
    let hour = Local::now().hour();
    let is_day = (6..18).contains(&hour);
    let mut hourly = Vec::with_capacity(6);
    let base_temps = [21, 20, 19, 18, 18, 19];
    for (idx, t) in base_temps.iter().enumerate() {
        let h = (hour + idx as u32) % 24;
        let label = if idx == 0 {
            "Today".to_string()
        } else {
            format!("{:02}", h)
        };
        let t_conv = convert_temp(*t as f64, unit);
        hourly.push(HourlyForecast {
            label,
            temp: t_conv,
            icon: if (6..18).contains(&h) {
                "partly-cloudy-day".into()
            } else {
                "partly-cloudy-night".into()
            },
            code: 2,
        });
    }
    WeatherData {
        city: if city.trim().is_empty() {
            "Ha Noi".to_string()
        } else {
            city.to_string()
        },
        latitude: 21.0285,
        longitude: 105.8542,
        temp: convert_temp(21.0, unit),
        high: convert_temp(23.0, unit),
        low: convert_temp(17.0, unit),
        unit: unit.to_string(),
        condition: "cloudy".to_string(),
        icon: if is_day { "cloudy" } else { "partly-cloudy-night" }.to_string(),
        is_day,
        hourly,
        updated_at: Local::now().timestamp(),
    }
}

fn convert_temp(celsius: f64, unit: &str) -> i32 {
    if unit.eq_ignore_ascii_case("F") {
        (celsius * 9.0 / 5.0 + 32.0).round() as i32
    } else {
        celsius.round() as i32
    }
}

pub fn map_wmo_code(code: i32, is_day: bool) -> (&'static str, &'static str) {
    match code {
        0 => (
            if is_day { "clear" } else { "clear night" },
            if is_day { "clear-day" } else { "clear-night" },
        ),
        1 | 2 => (
            "partly cloudy",
            if is_day {
                "partly-cloudy-day"
            } else {
                "partly-cloudy-night"
            },
        ),
        3 => ("cloudy", "cloudy"),
        45 | 48 => ("foggy", "fog"),
        51 | 53 | 55 | 56 | 57 => ("drizzle", "drizzle"),
        61 | 63 | 65 | 66 | 67 | 80 | 81 | 82 => ("rain", "rain"),
        71 | 73 | 75 | 77 | 85 | 86 => ("snow", "snow"),
        95 | 96 | 99 => ("thunderstorm", "thunderstorm"),
        _ => ("cloudy", "cloudy"),
    }
}

fn detect_location_by_ip() -> Option<(String, f64, f64)> {
    if let Some(v) = winhttp_get_json("https://ipwho.is/") {
        if v.get("success").and_then(|s| s.as_bool()).unwrap_or(false) {
            if let (Some(city), Some(lat), Some(lon)) = (
                v.get("city").and_then(|c| c.as_str()),
                v.get("latitude").and_then(|x| x.as_f64()),
                v.get("longitude").and_then(|x| x.as_f64()),
            ) {
                if !city.is_empty() {
                    return Some((city.to_string(), lat, lon));
                }
            }
        }
    }
    if let Some(v) = winhttp_get_json("http://ip-api.com/json/?fields=status,city,lat,lon") {
        if v.get("status").and_then(|s| s.as_str()) == Some("success") {
            if let (Some(city), Some(lat), Some(lon)) = (
                v.get("city").and_then(|c| c.as_str()),
                v.get("lat").and_then(|x| x.as_f64()),
                v.get("lon").and_then(|x| x.as_f64()),
            ) {
                if !city.is_empty() {
                    return Some((city.to_string(), lat, lon));
                }
            }
        }
    }
    None
}

pub fn search_cities(query: &str) -> Vec<CitySearchResult> {
    let q = query.trim();
    if q.len() < 2 {
        return Vec::new();
    }
    let url = format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={}&count=6&language=en&format=json",
        urlencoding::encode(q)
    );
    let Some(v) = winhttp_get_json(&url) else {
        return Vec::new();
    };
    let Some(arr) = v.get("results").and_then(|r| r.as_array()) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            Some(CitySearchResult {
                name: item.get("name")?.as_str()?.to_string(),
                country: item
                    .get("country")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
                admin1: item
                    .get("admin1")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
                latitude: item.get("latitude")?.as_f64()?,
                longitude: item.get("longitude")?.as_f64()?,
            })
        })
        .collect()
}

pub fn fetch_live_weather(cfg: &WeatherConfig) -> WeatherData {
    let unit = if cfg.unit.eq_ignore_ascii_case("F") {
        "F"
    } else {
        "C"
    };

    let (city, lat, lon) = if let (Some(lat), Some(lon)) = (cfg.latitude, cfg.longitude) {
        let c = if cfg.city.trim().is_empty() {
            "Ha Noi".to_string()
        } else {
            cfg.city.clone()
        };
        (c, lat, lon)
    } else if !cfg.city.trim().is_empty() {
        if let Some(first) = search_cities(&cfg.city).into_iter().next() {
            (first.name, first.latitude, first.longitude)
        } else {
            (cfg.city.clone(), 21.0285, 105.8542)
        }
    } else if let Some((c, la, lo)) = detect_location_by_ip() {
        (c, la, lo)
    } else if let Some(cached) = load_cached_weather() {
        (cached.city, cached.latitude, cached.longitude)
    } else {
        ("Ha Noi".to_string(), 21.0285, 105.8542)
    };

    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.4}&longitude={:.4}&current=temperature_2m,is_day,weather_code&hourly=temperature_2m,weather_code,is_day&daily=temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=2",
        lat, lon
    );

    if let Some(v) = winhttp_get_json(&url) {
        if let Some(parsed) = parse_open_meteo(&v, &city, lat, lon, unit) {
            save_cached_weather(&parsed);
            return parsed;
        }
    }

    if let Some(mut cached) = load_cached_weather() {
        if cached.unit != unit {
            let conv = |t: i32| -> i32 {
                if unit == "F" {
                    (t as f64 * 9.0 / 5.0 + 32.0).round() as i32
                } else {
                    ((t as f64 - 32.0) * 5.0 / 9.0).round() as i32
                }
            };
            cached.temp = conv(cached.temp);
            cached.high = conv(cached.high);
            cached.low = conv(cached.low);
            for h in &mut cached.hourly {
                h.temp = conv(h.temp);
            }
            cached.unit = unit.to_string();
        }
        return cached;
    }

    fallback_weather(&city, unit)
}

fn parse_open_meteo(
    v: &serde_json::Value,
    city: &str,
    lat: f64,
    lon: f64,
    unit: &str,
) -> Option<WeatherData> {
    let cur = v.get("current")?;
    let temp_c = cur.get("temperature_2m")?.as_f64()?;
    let code = cur.get("weather_code")?.as_i64().unwrap_or(2) as i32;
    let is_day = cur.get("is_day").and_then(|x| x.as_i64()).unwrap_or(1) == 1;
    let (condition, icon) = map_wmo_code(code, is_day);

    let daily = v.get("daily")?;
    let high_c = daily
        .get("temperature_2m_max")
        .and_then(|a| a.as_array())
        .and_then(|a| a.first())
        .and_then(|x| x.as_f64())
        .unwrap_or(temp_c + 2.0);
    let low_c = daily
        .get("temperature_2m_min")
        .and_then(|a| a.as_array())
        .and_then(|a| a.first())
        .and_then(|x| x.as_f64())
        .unwrap_or(temp_c - 3.0);

    let mut hourly = Vec::with_capacity(6);
    if let Some(h_obj) = v.get("hourly") {
        let times = h_obj.get("time").and_then(|a| a.as_array());
        let temps = h_obj.get("temperature_2m").and_then(|a| a.as_array());
        let codes = h_obj.get("weather_code").and_then(|a| a.as_array());
        let days = h_obj.get("is_day").and_then(|a| a.as_array());
        if let (Some(times), Some(temps), Some(codes)) = (times, temps, codes) {
            let now_prefix = Local::now().format("%Y-%m-%dT%H").to_string();
            let start_idx = times
                .iter()
                .position(|t| t.as_str().map(|s| s.starts_with(&now_prefix)).unwrap_or(false))
                .unwrap_or(0);
            for offset in 0..6 {
                let idx = start_idx + offset;
                if idx >= times.len() || idx >= temps.len() || idx >= codes.len() {
                    break;
                }
                let t_str = times[idx].as_str().unwrap_or("");
                let hour_str = t_str.get(11..13).unwrap_or("00");
                let label = if offset == 0 {
                    "Today".to_string()
                } else {
                    hour_str.to_string()
                };
                let hc = codes[idx].as_i64().unwrap_or(2) as i32;
                let h_is_day = days
                    .and_then(|d| d.get(idx))
                    .and_then(|x| x.as_i64())
                    .unwrap_or(1)
                    == 1;
                let (_, h_icon) = map_wmo_code(hc, h_is_day);
                let ht = temps[idx].as_f64().unwrap_or(temp_c);
                hourly.push(HourlyForecast {
                    label,
                    temp: convert_temp(ht, unit),
                    icon: h_icon.to_string(),
                    code: hc,
                });
            }
        }
    }

    Some(WeatherData {
        city: city.to_string(),
        latitude: lat,
        longitude: lon,
        temp: convert_temp(temp_c, unit),
        high: convert_temp(high_c, unit),
        low: convert_temp(low_c, unit),
        unit: unit.to_string(),
        condition: condition.to_string(),
        icon: icon.to_string(),
        is_day,
        hourly,
        updated_at: Local::now().timestamp(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_c_to_f_and_maps_codes() {
        assert_eq!(convert_temp(21.0, "C"), 21);
        assert_eq!(convert_temp(0.0, "F"), 32);
        assert_eq!(convert_temp(100.0, "F"), 212);
        assert_eq!(map_wmo_code(3, true), ("cloudy", "cloudy"));
        assert_eq!(map_wmo_code(0, false), ("clear night", "clear-night"));
    }
}
