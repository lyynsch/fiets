use rusqlite::{params, OptionalExtension};

use crate::database::{unix_ms_now, Database};
use crate::error::StoreError;
use crate::retry::RetryPolicy;

/**
 * The rider's profile. There is one rider for now: one row, saved over each time.
 */
#[derive(Clone)]
pub struct UserProfiles {
    database: Database,
}

/**
 * Who rides: a name, the weight and FTP if the rider gave them, and how the app shows dates
 * and the weight.
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserProfile {
    /** May be empty */
    pub name: String,
    pub weight_g: Option<u32>,
    /** W */
    pub ftp_w: Option<u16>,
    pub date_format: DateFormat,
    pub weight_unit: WeightUnit,
}

/**
 * How dates are written.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateFormat {
    /** As the operating system's language writes them */
    System,
    /** 31.12.2026 */
    DayMonthYearDots,
    /** 31/12/2026 */
    DayMonthYearSlashes,
    /** 12/31/2026 */
    MonthDayYear,
    /** 2026-12-31 */
    YearMonthDay,
}

impl DateFormat {
    /** The `date_format` column's value, which never changes */
    fn column(self) -> &'static str {
        match self {
            DateFormat::System => "system",
            DateFormat::DayMonthYearDots => "day_month_year_dots",
            DateFormat::DayMonthYearSlashes => "day_month_year_slashes",
            DateFormat::MonthDayYear => "month_day_year",
            DateFormat::YearMonthDay => "year_month_day",
        }
    }

    fn from_column(value: &str) -> DateFormat {
        match value {
            "day_month_year_dots" => DateFormat::DayMonthYearDots,
            "day_month_year_slashes" => DateFormat::DayMonthYearSlashes,
            "month_day_year" => DateFormat::MonthDayYear,
            "year_month_day" => DateFormat::YearMonthDay,
            // The schema allows only "system" besides these.
            _ => DateFormat::System,
        }
    }
}

/**
 * The unit the weight is shown and entered in. It is always stored in grams.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeightUnit {
    Kg,
    Lb,
}

impl WeightUnit {
    /** The `weight_unit` column's value, which never changes */
    fn column(self) -> &'static str {
        match self {
            WeightUnit::Kg => "kg",
            WeightUnit::Lb => "lb",
        }
    }

    fn from_column(value: &str) -> WeightUnit {
        match value {
            "lb" => WeightUnit::Lb,
            // The schema allows only "kg" besides this.
            _ => WeightUnit::Kg,
        }
    }
}

impl UserProfiles {
    pub(crate) fn new(database: Database) -> UserProfiles {
        UserProfiles { database }
    }

    /**
     * The saved profile, None before the first save.
     */
    pub async fn get(&self) -> Result<Option<UserProfile>, StoreError> {
        self.database
            .read(RetryPolicy::Interactive, |tx| {
                let profile = tx
                    .query_row(
                        "SELECT name, weight_g, ftp_w, date_format, weight_unit
                         FROM user_profile WHERE id = 1",
                        [],
                        |row| {
                            Ok(UserProfile {
                                name: row.get(0)?,
                                weight_g: row.get(1)?,
                                ftp_w: row.get(2)?,
                                date_format: DateFormat::from_column(
                                    row.get::<_, String>(3)?.as_str(),
                                ),
                                weight_unit: WeightUnit::from_column(
                                    row.get::<_, String>(4)?.as_str(),
                                ),
                            })
                        },
                    )
                    .optional()?;
                Ok(profile)
            })
            .await
    }

    /**
     * Saves the profile over the previous one and returns it as saved: the name without
     * leading and trailing spaces. A weight or FTP of 0 is refused; leave it out instead.
     */
    pub async fn save(&self, profile: &UserProfile) -> Result<UserProfile, StoreError> {
        let profile = UserProfile {
            name: profile.name.trim().to_owned(),
            ..profile.clone()
        };
        if profile.weight_g == Some(0) {
            return Err(StoreError::InvalidProfile(
                "The weight must be more than 0 kg.",
            ));
        }
        if profile.ftp_w == Some(0) {
            return Err(StoreError::InvalidProfile("The FTP must be more than 0 W."));
        }
        let updated_at = unix_ms_now();

        let saved = profile.clone();
        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                tx.execute(
                    "INSERT INTO user_profile
                       (id, name, weight_g, ftp_w, date_format, weight_unit, updated_at)
                     VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6)
                     ON CONFLICT (id) DO UPDATE SET
                       name = excluded.name,
                       weight_g = excluded.weight_g,
                       ftp_w = excluded.ftp_w,
                       date_format = excluded.date_format,
                       weight_unit = excluded.weight_unit,
                       updated_at = excluded.updated_at",
                    params![
                        saved.name,
                        saved.weight_g,
                        saved.ftp_w,
                        saved.date_format.column(),
                        saved.weight_unit.column(),
                        updated_at
                    ],
                )?;
                Ok(())
            })
            .await?;
        Ok(profile)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tempfile::TempDir;

    use super::*;
    use crate::Store;

    // Real SQLite in a temp dir, in real time (see database.rs).

    #[tokio::test]
    async fn there_is_no_profile_before_the_first_save() {
        let (_dir, profiles) = profiles();

        assert_eq!(profiles.get().await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_saved_profile_reads_back() {
        let (_dir, profiles) = profiles();

        let saved = profiles.save(&lyn()).await.unwrap();

        assert_eq!(saved, lyn());
        assert_eq!(profiles.get().await.unwrap(), Some(lyn()));
    }

    #[tokio::test]
    async fn saving_again_replaces_the_profile() {
        let (dir, profiles) = profiles();
        profiles.save(&lyn()).await.unwrap();
        let changed = UserProfile {
            weight_g: None,
            ftp_w: Some(260),
            ..lyn()
        };

        profiles.save(&changed).await.unwrap();
        profiles.save(&changed).await.unwrap();

        assert_eq!(profiles.get().await.unwrap(), Some(changed));
        assert_eq!(row_count(&dir), 1);
    }

    #[tokio::test]
    async fn every_date_format_and_weight_unit_reads_back() {
        let (_dir, profiles) = profiles();
        let date_formats = [
            DateFormat::System,
            DateFormat::DayMonthYearDots,
            DateFormat::DayMonthYearSlashes,
            DateFormat::MonthDayYear,
            DateFormat::YearMonthDay,
        ];

        for (date_format, weight_unit) in date_formats
            .into_iter()
            .flat_map(|format| [(format, WeightUnit::Kg), (format, WeightUnit::Lb)])
        {
            let profile = UserProfile {
                date_format,
                weight_unit,
                ..lyn()
            };

            profiles.save(&profile).await.unwrap();

            assert_eq!(profiles.get().await.unwrap(), Some(profile));
        }
    }

    #[tokio::test]
    async fn the_name_is_trimmed_and_may_be_empty() {
        let (_dir, profiles) = profiles();

        let padded = profiles
            .save(&UserProfile {
                name: "  Lyn ".into(),
                ..lyn()
            })
            .await
            .unwrap();
        let empty = profiles
            .save(&UserProfile {
                name: "   ".into(),
                ..lyn()
            })
            .await
            .unwrap();

        assert_eq!(padded.name, "Lyn");
        assert_eq!(empty.name, "");
        assert_eq!(profiles.get().await.unwrap().unwrap().name, "");
    }

    #[tokio::test]
    async fn a_zero_weight_or_ftp_is_refused_and_nothing_changes() {
        let (_dir, profiles) = profiles();
        profiles.save(&lyn()).await.unwrap();

        let no_weight = profiles
            .save(&UserProfile {
                weight_g: Some(0),
                ..lyn()
            })
            .await
            .unwrap_err();
        let no_ftp = profiles
            .save(&UserProfile {
                ftp_w: Some(0),
                ..lyn()
            })
            .await
            .unwrap_err();

        assert_eq!(no_weight.to_string(), "The weight must be more than 0 kg.");
        assert_eq!(no_ftp.to_string(), "The FTP must be more than 0 W.");
        assert!(!no_weight.is_transient());
        assert_eq!(profiles.get().await.unwrap(), Some(lyn()));
    }

    #[tokio::test]
    async fn the_time_of_the_save_is_kept() {
        let (dir, profiles) = profiles();
        let before = unix_ms_now();

        profiles.save(&lyn()).await.unwrap();

        let updated_at: i64 = connection(&dir)
            .query_row("SELECT updated_at FROM user_profile", [], |row| row.get(0))
            .unwrap();
        assert!(updated_at >= before, "{updated_at} < {before}");
    }

    fn profiles() -> (TempDir, UserProfiles) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("fliets.db"), Arc::new(|_| {}));
        (dir, store.profiles)
    }

    fn lyn() -> UserProfile {
        UserProfile {
            name: "Lyn".into(),
            weight_g: Some(64_500),
            ftp_w: Some(245),
            date_format: DateFormat::System,
            weight_unit: WeightUnit::Kg,
        }
    }

    fn connection(dir: &TempDir) -> rusqlite::Connection {
        rusqlite::Connection::open(dir.path().join("fliets.db")).unwrap()
    }

    fn row_count(dir: &TempDir) -> i64 {
        connection(dir)
            .query_row("SELECT count(*) FROM user_profile", [], |row| row.get(0))
            .unwrap()
    }
}
