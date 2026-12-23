//! Experience by level: the one place smt works out what a level costs. The character lists,
//! the character sheet and the class page's experience table all use it.
//!
//! The formula is the engine's own (`silvermere_rules::progression`). Its percentage, called
//! `modifier` here, is the class's `exp` and the race's `exp` added.

use silvermere_rules::progression::exp_needed_for_level;

/// The last level the class page's table shows.
pub const TABLE_LEVELS: i64 = 50;

/// The total experience a character must have to be `level`: what TRAIN asks of a character
/// of the level below, and what the engine gives a character it makes at `level`. Level 1
/// (and anything lower) needs 0. A character with less than this for his level loses levels
/// when he enters the game.
///
/// The engine adds the percentages in 16 bits, so `modifier` keeps its low 16 bits.
pub fn exp_for_level(level: i64, modifier: i64) -> u64 {
    let level = level.clamp(0, i64::from(u16::MAX)) as u16;
    exp_needed_for_level(level, modifier as i16)
}

/// The experience still needed for level `level` + 1 when `have` is held.
pub fn exp_to_next(level: i64, modifier: i64, have: u64) -> u64 {
    exp_for_level(level.saturating_add(1), modifier).saturating_sub(have)
}

/// One level of an [`exp_table`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct LevelExp {
    pub level: i64,
    /// The total experience needed to be this level ([`exp_for_level`]).
    pub total: u64,
    /// The part of it earned since the level before; 0 for level 1.
    pub step: u64,
}

/// Levels 1 to `to`, with the experience each needs.
pub fn exp_table(modifier: i64, to: i64) -> Vec<LevelExp> {
    (1..=to)
        .map(|level| {
            let total = exp_for_level(level, modifier);
            LevelExp {
                level,
                total,
                step: total.saturating_sub(exp_for_level(level - 1, modifier)),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // A Kang Witchunter (+65), worked by hand in the engine's tests (first_levels_by_hand):
    // 1650; x40/20 = 3300; x44/24 = 6050; x44/24 = 11091; x48/28 = 19013; ...
    #[test]
    fn the_first_levels_by_hand() {
        let want = [
            0, 1_650, 3_300, 6_050, 11_091, 19_013, 32_593, 52_963, 86_064,
        ];
        let table = exp_table(65, 9);
        assert_eq!(table.iter().map(|l| l.total).collect::<Vec<_>>(), want);
        assert_eq!(table[0].level, 1);
        assert_eq!(table[8].level, 9);
        assert_eq!((table[0].step, table[1].step), (0, 1_650));
        assert_eq!(table[3].step, 6_050 - 3_300);
    }

    // The engine's oracle fixture (expneeded.json) counts steps above level 1: its row 49 is
    // level 50.
    #[test]
    fn higher_levels_match_the_engines_oracle() {
        for (level, modifier, want) in [
            (2, -20, 800),
            (11, -20, 100_954),
            (34, -20, 23_095_198),
            (50, -20, 216_114_400),
            (11, 0, 126_191),
            (50, 0, 270_140_500),
            (34, 65, 47_641_900),
            (49, 65, 387_662_700),
            (50, 65, 445_812_100),
            (50, 200, 810_606_100),
        ] {
            assert_eq!(
                exp_for_level(level, modifier),
                want,
                "level {level} at {modifier}%"
            );
        }
    }

    #[test]
    fn level_1_and_below_need_nothing() {
        for level in [i64::MIN, -1, 0, 1] {
            assert_eq!(exp_for_level(level, 65), 0);
        }
    }

    #[test]
    fn to_next_is_what_training_still_asks() {
        // level 1 to 2 at +65: 1650
        assert_eq!(exp_to_next(1, 65, 0), 1_650);
        assert_eq!(exp_to_next(1, 65, 1_000), 650);
        assert_eq!(exp_to_next(1, 65, 9_999), 0);
    }

    #[test]
    fn every_level_of_the_table_costs_more_than_the_last() {
        for modifier in -50..=400 {
            let table = exp_table(modifier, TABLE_LEVELS);
            assert_eq!(table.len(), 50);
            assert!(
                table.windows(2).all(|w| w[0].total < w[1].total),
                "at {modifier}%"
            );
        }
    }
}
