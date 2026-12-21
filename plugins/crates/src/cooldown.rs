use super::*;
use chrono::{DateTime, NaiveDate, TimeDelta, Utc};

pub struct Cooldown {
    pub label: String,
    latest: DateTime<Utc>,
}

impl Cooldown {
    pub fn read() -> Outcome<Option<Self>> {
        Self::at(std::time::SystemTime::now().into())
    }

    pub fn at(now: DateTime<Utc>) -> Outcome<Option<Self>> {
        match host::setting_string("releasePolicy").as_deref() {
            None | Some("off") => Ok(None),
            Some("days") => {
                let days = host::setting_number("releaseDays").unwrap_or(7.);
                if !(1.0..=36500.).contains(&days) || days.fract() != 0. {
                    return Err("Set the minimum release age to 1–36500 whole days.".into());
                }
                Ok(Some(Self {
                    latest: now - TimeDelta::days(days as i64),
                    label: format!(
                        "Minimum age · {days} {}",
                        if days == 1. { "day" } else { "days" }
                    ),
                }))
            }
            Some("date") => {
                let text = host::setting_string("releaseDate").unwrap_or_default();
                let day = NaiveDate::parse_from_str(&text, "%Y-%m-%d")
                    .ok()
                    .filter(|date| text.len() == 10 && date.to_string() == text)
                    .ok_or(
                        "Set the release cutoff to a valid YYYY-MM-DD date in plugin settings.",
                    )?;
                Ok(Some(Self {
                    latest: day
                        .and_hms_nano_opt(23, 59, 59, 999_999_999)
                        .unwrap()
                        .and_utc(),
                    label: format!("Through {day} UTC"),
                }))
            }
            _ => Err("Unknown release cooldown setting.".into()),
        }
    }

    pub fn allows(&self, timestamp: &Value) -> bool {
        timestamp
            .as_str()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .is_some_and(|date| date <= self.latest)
    }
}
