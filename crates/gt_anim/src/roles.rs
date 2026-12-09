//! The bones every human rig has, and the names one rig gives them.

/// The posable bones every human rig has.
///
/// The order is part of the contract: a table indexed by `role as usize` relies on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoneRole {
    Hips,
    Spine,
    Chest,
    Head,
    UpperArmL,
    ForearmL,
    UpperArmR,
    ForearmR,
    ThighL,
    ShinL,
    FootL,
    ThighR,
    ShinR,
    FootR,
}

impl BoneRole {
    pub const COUNT: usize = 14;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Hips,
        Self::Spine,
        Self::Chest,
        Self::Head,
        Self::UpperArmL,
        Self::ForearmL,
        Self::UpperArmR,
        Self::ForearmR,
        Self::ThighL,
        Self::ShinL,
        Self::FootL,
        Self::ThighR,
        Self::ShinR,
        Self::FootR,
    ];

    /// The same bone on the body's right side, or left.
    pub fn mirror(self) -> Self {
        match self {
            Self::UpperArmL => Self::UpperArmR,
            Self::ForearmL => Self::ForearmR,
            Self::ThighL => Self::ThighR,
            Self::ShinL => Self::ShinR,
            Self::FootL => Self::FootR,
            Self::UpperArmR => Self::UpperArmL,
            Self::ForearmR => Self::ForearmL,
            Self::ThighR => Self::ThighL,
            Self::ShinR => Self::ShinL,
            Self::FootR => Self::FootL,
            middle => middle,
        }
    }
}

/// The names one rig gives its [`BoneRole`]s, one per role in `BoneRole::ALL` order.
///
/// The game supplies each rig's names; the crate has no preset. A Rigify-style rig names
/// them `hips`, `spine`, `chest`, `head`, `upper_arm.L`, `forearm.L`, `upper_arm.R`,
/// `forearm.R`, `thigh.L`, `shin.L`, `foot.L`, `thigh.R`, `shin.R` and `foot.R`. A game
/// that also uses `gt_ragdoll` passes the same names to both.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoleNames([String; BoneRole::COUNT]);

impl RoleNames {
    /// The names, in `BoneRole::ALL` order.
    pub fn new(names: [&str; BoneRole::COUNT]) -> Self {
        Self(names.map(String::from))
    }

    /// The bone name of a role.
    pub fn name(&self, role: BoneRole) -> &str {
        &self.0[role as usize]
    }

    /// The role a bone name stands for; the first role in `BoneRole::ALL` order when two
    /// roles share the name. `None` for a name that is no role's, such as a suffixed one.
    pub fn role(&self, bone: &str) -> Option<BoneRole> {
        BoneRole::ALL
            .into_iter()
            .find(|&role| self.name(role) == bone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [&str; BoneRole::COUNT] = [
        "hips",
        "spine",
        "chest",
        "head",
        "upper_arm.L",
        "forearm.L",
        "upper_arm.R",
        "forearm.R",
        "thigh.L",
        "shin.L",
        "foot.L",
        "thigh.R",
        "shin.R",
        "foot.R",
    ];

    #[test]
    fn the_roles_keep_their_order() {
        assert_eq!(BoneRole::COUNT, 14);
        for (index, role) in BoneRole::ALL.into_iter().enumerate() {
            assert_eq!(role as usize, index, "{role:?}");
        }
        assert_eq!(BoneRole::ALL[0], BoneRole::Hips);
        assert_eq!(BoneRole::ALL[8], BoneRole::ThighL);
        assert_eq!(BoneRole::ALL[13], BoneRole::FootR);
    }

    #[test]
    fn mirror_swaps_sides_and_keeps_the_middle() {
        let twins = [
            (BoneRole::UpperArmL, BoneRole::UpperArmR),
            (BoneRole::ForearmL, BoneRole::ForearmR),
            (BoneRole::ThighL, BoneRole::ThighR),
            (BoneRole::ShinL, BoneRole::ShinR),
            (BoneRole::FootL, BoneRole::FootR),
        ];
        for (left, right) in twins {
            assert_eq!(left.mirror(), right);
            assert_eq!(right.mirror(), left);
        }
        for middle in [
            BoneRole::Hips,
            BoneRole::Spine,
            BoneRole::Chest,
            BoneRole::Head,
        ] {
            assert_eq!(middle.mirror(), middle);
        }
        for role in BoneRole::ALL {
            assert_eq!(role.mirror().mirror(), role);
        }
    }

    #[test]
    fn names_find_roles_and_roles_find_names() {
        let names = RoleNames::new(NAMES);
        for role in BoneRole::ALL {
            assert_eq!(names.name(role), NAMES[role as usize]);
            assert_eq!(names.role(names.name(role)), Some(role));
        }
        assert_eq!(names.role("thigh.L.001"), None);
        assert_eq!(names.role(""), None);

        let mut shared = NAMES;
        shared[BoneRole::Chest as usize] = "spine";
        let names = RoleNames::new(shared);
        assert_eq!(names.role("spine"), Some(BoneRole::Spine));
        assert_eq!(names.role("chest"), None);
    }
}
