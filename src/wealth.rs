//! A purse summed up in its top coin: `12.34p`.
//!
//! The coins are added up in copper at the game's rates (10 copper a silver, 10 silver a
//! gold, 100 gold a platinum, 100 platinum a runic) and shown in the largest coin the total
//! reaches, with as many decimals as that coin has places below it, up to 2. Lower places
//! are cut off, not rounded, so a purse never shows more than it holds.

use silvermere_rules::economy::{COPPERPERSILV, GOLDPERPLAT, PLATPERRUNIC, SILVPERGOLD};

/// The five coins carried.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Purse {
    pub copper: i64,
    pub silver: i64,
    pub gold: i64,
    pub platinum: i64,
    pub runic: i64,
}

const SILVER: i128 = COPPERPERSILV as i128;
const GOLD: i128 = SILVER * SILVPERGOLD as i128;
const PLATINUM: i128 = GOLD * GOLDPERPLAT as i128;
const RUNIC: i128 = PLATINUM * PLATPERRUNIC as i128;

impl Purse {
    /// The whole purse in copper.
    pub fn copper_value(&self) -> i128 {
        i128::from(self.copper)
            + i128::from(self.silver) * SILVER
            + i128::from(self.gold) * GOLD
            + i128::from(self.platinum) * PLATINUM
            + i128::from(self.runic) * RUNIC
    }
}

/// `copper` in its top coin.
pub fn summary(copper: i128) -> String {
    let (unit, letter, places) = if copper >= RUNIC {
        (RUNIC, 'r', 2)
    } else if copper >= PLATINUM {
        (PLATINUM, 'p', 2)
    } else if copper >= GOLD {
        (GOLD, 'g', 2)
    } else if copper >= SILVER {
        (SILVER, 's', 1)
    } else {
        (1, 'c', 0)
    };
    let whole = copper / unit;
    if places == 0 {
        return format!("{whole}{letter}");
    }
    let scale = 10i128.pow(places);
    let frac = copper % unit * scale / unit;
    format!("{whole}.{frac:0width$}{letter}", width = places as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(copper: i64, silver: i64, gold: i64, platinum: i64, runic: i64) -> String {
        summary(
            Purse {
                copper,
                silver,
                gold,
                platinum,
                runic,
            }
            .copper_value(),
        )
    }

    #[test]
    fn the_top_coin_with_up_to_two_decimals() {
        assert_eq!(p(0, 0, 0, 0, 0), "0c");
        assert_eq!(p(9, 0, 0, 0, 0), "9c");
        assert_eq!(p(5, 1, 0, 0, 0), "1.5s");
        assert_eq!(p(0, 9, 0, 0, 0), "9.0s");
        assert_eq!(p(5, 3, 12, 0, 0), "12.35g");
        assert_eq!(p(0, 0, 99, 0, 0), "99.00g");
        assert_eq!(p(0, 0, 34, 12, 0), "12.34p");
        assert_eq!(p(0, 0, 0, 5, 1), "1.05r");
    }

    #[test]
    fn one_whole_coin_is_shown_in_that_coin() {
        assert_eq!(p(10, 0, 0, 0, 0), "1.0s");
        assert_eq!(p(0, 10, 0, 0, 0), "1.00g");
        assert_eq!(p(0, 0, 100, 0, 0), "1.00p");
        assert_eq!(p(0, 0, 0, 100, 0), "1.00r");
    }

    #[test]
    fn lower_places_are_cut_not_rounded() {
        // 1 platinum, 99 gold, 9 silver, 9 copper: 1.9999p
        assert_eq!(p(9, 9, 99, 1, 0), "1.99p");
        assert_eq!(p(9, 9, 0, 0, 0), "9.9s");
    }

    #[test]
    fn coins_carried_in_lower_kinds_count_up() {
        // 250 copper is 2.5 gold
        assert_eq!(p(250, 0, 0, 0, 0), "2.50g");
        assert_eq!(p(0, 0, 0, 250, 0), "2.50r");
    }
}
