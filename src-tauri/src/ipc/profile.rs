use serde::{Deserialize, Serialize};
use fliets_store::user_profiles::{self, DateFormat, WeightUnit};

/**
 * The rider's profile as the frontend shows and edits it. `UserProfile` in
 * src/profile/profile.models.ts.
 */
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserProfile {
    pub name: String,
    /** kg, stored to the gram */
    pub weight_kg: Option<f64>,
    /** W */
    pub ftp: Option<u16>,
    pub date_format: DateFormatDto,
    pub weight_unit: WeightUnitDto,
}

/** `DateFormat` in src/profile/profile.models.ts */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DateFormatDto {
    System,
    DayMonthYearDots,
    DayMonthYearSlashes,
    MonthDayYear,
    YearMonthDay,
}

/** `WeightUnit` in src/profile/profile.models.ts */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WeightUnitDto {
    Kg,
    Lb,
}

impl From<DateFormat> for DateFormatDto {
    fn from(format: DateFormat) -> DateFormatDto {
        match format {
            DateFormat::System => DateFormatDto::System,
            DateFormat::DayMonthYearDots => DateFormatDto::DayMonthYearDots,
            DateFormat::DayMonthYearSlashes => DateFormatDto::DayMonthYearSlashes,
            DateFormat::MonthDayYear => DateFormatDto::MonthDayYear,
            DateFormat::YearMonthDay => DateFormatDto::YearMonthDay,
        }
    }
}

impl From<DateFormatDto> for DateFormat {
    fn from(format: DateFormatDto) -> DateFormat {
        match format {
            DateFormatDto::System => DateFormat::System,
            DateFormatDto::DayMonthYearDots => DateFormat::DayMonthYearDots,
            DateFormatDto::DayMonthYearSlashes => DateFormat::DayMonthYearSlashes,
            DateFormatDto::MonthDayYear => DateFormat::MonthDayYear,
            DateFormatDto::YearMonthDay => DateFormat::YearMonthDay,
        }
    }
}

impl From<WeightUnit> for WeightUnitDto {
    fn from(unit: WeightUnit) -> WeightUnitDto {
        match unit {
            WeightUnit::Kg => WeightUnitDto::Kg,
            WeightUnit::Lb => WeightUnitDto::Lb,
        }
    }
}

impl From<WeightUnitDto> for WeightUnit {
    fn from(unit: WeightUnitDto) -> WeightUnit {
        match unit {
            WeightUnitDto::Kg => WeightUnit::Kg,
            WeightUnitDto::Lb => WeightUnit::Lb,
        }
    }
}

impl From<user_profiles::UserProfile> for UserProfile {
    fn from(profile: user_profiles::UserProfile) -> UserProfile {
        UserProfile {
            name: profile.name,
            weight_kg: profile.weight_g.map(|grams| f64::from(grams) / 1000.0),
            ftp: profile.ftp_w,
            date_format: profile.date_format.into(),
            weight_unit: profile.weight_unit.into(),
        }
    }
}

impl From<UserProfile> for user_profiles::UserProfile {
    /**
     * Rounds the weight to the gram. `as` saturates, so a negative weight becomes 0 g, which
     * the store refuses with a message saying why.
     */
    fn from(profile: UserProfile) -> user_profiles::UserProfile {
        user_profiles::UserProfile {
            name: profile.name,
            weight_g: profile.weight_kg.map(|kg| (kg * 1000.0).round() as u32),
            ftp_w: profile.ftp,
            date_format: profile.date_format.into(),
            weight_unit: profile.weight_unit.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_weight_is_stored_to_the_gram() {
        let stored = user_profiles::UserProfile::from(profile(Some(64.5004)));

        assert_eq!(stored.weight_g, Some(64_500));
        assert_eq!(UserProfile::from(stored), profile(Some(64.5)));
    }

    #[test]
    fn a_negative_weight_becomes_zero_which_the_store_refuses() {
        let stored = user_profiles::UserProfile::from(profile(Some(-3.0)));

        assert_eq!(stored.weight_g, Some(0));
    }

    #[test]
    fn a_missing_weight_stays_missing() {
        let stored = user_profiles::UserProfile::from(profile(None));

        assert_eq!(stored.weight_g, None);
    }

    #[test]
    fn the_date_format_and_the_unit_survive_both_ways() {
        let stored = user_profiles::UserProfile::from(profile(Some(64.5)));

        assert_eq!(stored.date_format, DateFormat::DayMonthYearDots);
        assert_eq!(stored.weight_unit, WeightUnit::Lb);
        assert_eq!(UserProfile::from(stored), profile(Some(64.5)));
    }

    #[test]
    fn is_camel_case_both_ways() {
        let json = serde_json::json!({
            "name": "Lyn",
            "weightKg": 64.5,
            "ftp": 245,
            "dateFormat": "dayMonthYearDots",
            "weightUnit": "lb",
        });

        let profile: UserProfile = serde_json::from_value(json.clone()).unwrap();

        assert_eq!(profile, self::profile(Some(64.5)));
        assert_eq!(serde_json::to_value(profile).unwrap(), json);
    }

    fn profile(weight_kg: Option<f64>) -> UserProfile {
        UserProfile {
            name: "Lyn".into(),
            weight_kg,
            ftp: Some(245),
            date_format: DateFormatDto::DayMonthYearDots,
            weight_unit: WeightUnitDto::Lb,
        }
    }
}
