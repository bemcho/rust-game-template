//! The body as data: which named bones carry which physical parts, how they are jointed,
//! where the hands and feet touch, and the authored brace and get-up poses.

/// One collision layer per physical part. Bit zero belongs to the world.
pub(crate) const MAX_PARTS: usize = u32::BITS as usize - 1;

/// One physical part's shape in model units; scaled by its bone's scale when spawned.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PartShape {
    /// A box of this full size (x, y, z).
    Box {
        size: [f32; 3],
    },
    /// A capsule along the bone's y; `length` runs end to end, caps included.
    Capsule {
        radius: f32,
        length: f32,
    },
    Sphere {
        radius: f32,
    },
}

/// How a part turns against its parent, in radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JointLimit {
    /// Swing within ±`swing`, twist about the bone within ±`twist`.
    Ball { swing: f32, twist: f32 },
    /// A hinge about the bone's local x, from `min` to `max`.
    Hinge { min: f32, max: f32 },
}

/// What a part is, for the self-collision filter and the rest test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartKind {
    /// Pelvis, spine, chest: the arms may overlap it. Core when measuring rest.
    Torso,
    /// Core when measuring rest.
    Head,
    /// May overlap the torso. A limb when measuring rest.
    Arm,
    /// A limb when measuring rest.
    Leg,
}

impl PartKind {
    /// Whether the part is judged by the core drift rather than the limbs'.
    pub(crate) fn core(self) -> bool {
        matches!(self, Self::Torso | Self::Head)
    }
}

/// One rigid body of the ragdoll and the joint that holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct RagdollPart {
    /// The bone it follows, an index into `RagdollBody::bones`.
    pub bone: usize,
    /// The part it hangs from, an earlier one; `None` only for part 0.
    pub parent: Option<usize>,
    /// Its centre in the bone's space, model units.
    pub center: [f32; 3],
    pub shape: PartShape,
    /// The joint to its parent (unused on part 0).
    pub limit: JointLimit,
    pub kind: PartKind,
}

/// A hand or a foot with no part of its own: two support and clearance samples, at the
/// bone's head and `length` along its y, `radius` above the lowest point. A rise keeps the
/// middle of the `foot` samples under the standing root.
#[derive(Clone, Debug, PartialEq)]
pub struct ContactSample {
    /// An index into `RagdollBody::bones`.
    pub bone: usize,
    /// Model units.
    pub length: f32,
    /// Model units.
    pub radius: f32,
    pub foot: bool,
}

/// One stage of an authored get-up, at `at` (0..1) of the rise: each bone is its bind
/// rotation turned `pitch[bone]` degrees about its local x.
#[derive(Clone, Debug, PartialEq)]
pub struct GetUpKey {
    pub at: f32,
    pub pitch: Vec<f32>,
}

/// The body: which named bones carry which parts. Part 0 is the root and follows bone 0,
/// the pelvis, which the rise moves for support.
#[derive(Clone, Debug, PartialEq)]
pub struct RagdollBody {
    /// Bone names, found among the model's descendants.
    pub bones: Vec<String>,
    pub parts: Vec<RagdollPart>,
    pub contacts: Vec<ContactSample>,
    /// The anticipatory brace at full strength: (bone, degrees about its local x).
    pub brace: Vec<(usize, f32)>,
    /// Get-up keys, `at` rising, for a body lying face up.
    pub face_up: Vec<GetUpKey>,
    /// Get-up keys, `at` rising, for a body lying face down.
    pub face_down: Vec<GetUpKey>,
}

impl RagdollBody {
    /// A humanoid on Rigify-style bone names, about one model unit tall (scale the model):
    /// pelvis, spine, chest and head; upper arms and forearms; thighs and shins.
    pub fn humanoid() -> Self {
        use PartKind::{Arm, Head, Leg, Torso};
        let bones = [
            "hips",
            "spine",
            "chest",
            "neck",
            "head",
            "shoulder.L",
            "upper_arm.L",
            "forearm.L",
            "hand.L",
            "shoulder.R",
            "upper_arm.R",
            "forearm.R",
            "hand.R",
            "thigh.L",
            "shin.L",
            "foot.L",
            "thigh.R",
            "shin.R",
            "foot.R",
        ];
        // Dimensions are in model units, from the bone segment lengths of a human rig.
        // Parent indices are physical, not the skeleton's parenting.
        let parts = vec![
            cuboid(0, None, 0.025, [0.17, 0.12, 0.12], ball(0.0, 0.0), Torso),
            cuboid(
                1,
                Some(0),
                0.048,
                [0.17, 0.10, 0.12],
                ball(0.35, 0.25),
                Torso,
            ),
            cuboid(
                2,
                Some(1),
                0.055,
                [0.23, 0.13, 0.13],
                ball(0.35, 0.25),
                Torso,
            ),
            RagdollPart {
                bone: 4,
                parent: Some(2),
                center: [0.0, 0.047, 0.0],
                shape: PartShape::Sphere { radius: 0.065 },
                limit: ball(0.65, 0.45),
                kind: Head,
            },
            limb(6, 2, 0.145, 0.034, ball(1.3, 0.65), Arm),
            limb(7, 4, 0.155, 0.030, hinge(-1.65, 0.25), Arm),
            limb(10, 2, 0.145, 0.034, ball(1.3, 0.65), Arm),
            limb(11, 6, 0.155, 0.030, hinge(-1.65, 0.25), Arm),
            limb(13, 0, 0.216, 0.048, ball(1.05, 0.45), Leg),
            limb(14, 8, 0.195, 0.038, hinge(-0.18, 1.65), Leg),
            limb(16, 0, 0.216, 0.048, ball(1.05, 0.45), Leg),
            limb(17, 10, 0.195, 0.038, hinge(-0.18, 1.65), Leg),
        ];
        let hand = |bone| ContactSample {
            bone,
            length: 0.055,
            radius: 0.023,
            foot: false,
        };
        let foot = |bone| ContactSample {
            bone,
            length: 0.075,
            radius: 0.026,
            foot: true,
        };

        // Authored get-up landmarks. Face down presses from the forearms into a kneel;
        // face up moves from tucked knees through a seated plant before rising. Both meet
        // in a common crouch and end at the idle pose the game gives, not the bind pose.
        let crouch = Stage {
            at: 0.76,
            hips: 23.0,
            spine: 12.0,
            thigh: [-76.0, -72.0],
            knee: [103.0, 100.0],
            ankle: [-28.0, -26.0],
            arm: [-31.0, -28.0],
            elbow: [-32.0, -30.0],
        };
        let face_up = [
            Stage {
                at: 0.25,
                hips: -62.0,
                spine: 18.0,
                thigh: [-72.0, -68.0],
                knee: [110.0, 105.0],
                ankle: [-6.0, -8.0],
                arm: [24.0, 18.0],
                elbow: [-48.0, -44.0],
            },
            Stage {
                at: 0.52,
                hips: -20.0,
                spine: 24.0,
                thigh: [-119.0, -105.0],
                knee: [106.0, 100.0],
                ankle: [-22.0, -17.0],
                arm: [-28.0, 15.0],
                elbow: [-40.0, -24.0],
            },
            crouch,
        ];
        let face_down = [
            Stage {
                at: 0.25,
                hips: 74.0,
                spine: -8.0,
                thigh: [-10.0, -25.0],
                knee: [35.0, 64.0],
                ankle: [-14.0, -24.0],
                arm: [-15.0, -24.0],
                elbow: [-78.0, -70.0],
            },
            Stage {
                at: 0.52,
                hips: 82.0,
                spine: 3.0,
                thigh: [-110.0, -82.0],
                knee: [110.0, 100.0],
                ankle: [-30.0, -20.0],
                arm: [-70.0, -66.0],
                elbow: [-17.0, -19.0],
            },
            crouch,
        ];

        Self {
            bones: bones.map(String::from).to_vec(),
            parts,
            contacts: vec![hand(8), hand(12), foot(15), foot(18)],
            brace: vec![
                (1, 6.0),
                (2, 8.0),
                (3, -3.0),
                (4, -5.0),
                (6, -30.0),
                (7, -28.0),
                (10, -30.0),
                (11, -28.0),
            ],
            face_up: face_up.map(Stage::key).to_vec(),
            face_down: face_down.map(Stage::key).to_vec(),
        }
    }

    /// Sixteen named joints, Y up, Z forward, limbs down at rest, for a 1.75 m model in
    /// metres. The character root is an entity above the joint `Root`: a walk moves that
    /// joint, so the rise has to bring it back to the idle with the others.
    /// `Ragdoll::resolve_scaled` fits the limbs and feet to the model's bind pose.
    pub fn compact_humanoid() -> Self {
        use PartKind::{Arm, Head, Leg, Torso};
        let bones = [
            "Hips",
            "Spine",
            "Head",
            "Arm.L",
            "Forearm.L",
            "Hand.L",
            "Arm.R",
            "Forearm.R",
            "Hand.R",
            "Thigh.L",
            "Shin.L",
            "Foot.L",
            "Thigh.R",
            "Shin.R",
            "Foot.R",
            "Root",
        ];
        let mut parts = vec![
            cuboid(0, None, 0.0, [0.30, 0.20, 0.21], ball(0.0, 0.0), Torso),
            cuboid(
                1,
                Some(0),
                0.15,
                [0.35, 0.38, 0.22],
                ball(0.65, 0.45),
                Torso,
            ),
            RagdollPart {
                bone: 2,
                parent: Some(1),
                center: [0.0, 0.07, 0.0],
                shape: PartShape::Sphere { radius: 0.115 },
                limit: ball(0.65, 0.45),
                kind: Head,
            },
        ];
        let mut contacts = Vec::new();
        for (bone, parent, lengths, radii, limit, kind) in [
            (3, 1, [0.30, 0.32], [0.06, 0.05], ball(1.3, 0.65), Arm),
            (6, 1, [0.30, 0.32], [0.06, 0.05], ball(1.3, 0.65), Arm),
            (9, 0, [0.45, 0.53], [0.085, 0.065], ball(1.2, 0.45), Leg),
            (12, 0, [0.45, 0.53], [0.085, 0.065], ball(1.2, 0.45), Leg),
        ] {
            let proximal = parts.len();
            let leg = kind == Leg;
            let distal = if leg {
                hinge(-0.05, 2.1)
            } else {
                hinge(-2.0, 0.1)
            };
            for (i, p, joint) in [(0, parent, limit), (1, proximal, distal)] {
                let mut part = limb(bone + i, p, lengths[i], radii[i], joint, kind);
                part.center[1] *= -1.0;
                parts.push(part);
            }
            contacts.push(ContactSample {
                bone: bone + 2,
                length: 0.0,
                radius: if leg { 0.08 } else { 0.05 },
                foot: leg,
            });
        }
        let compact = |key: GetUpKey| {
            let p = key.pitch;
            GetUpKey {
                at: key.at,
                pitch: vec![
                    p[0],
                    p[1] + p[2],
                    p[3] + p[4],
                    p[6],
                    p[7],
                    p[8],
                    p[10],
                    p[11],
                    p[12],
                    p[13],
                    p[14],
                    p[15],
                    p[16],
                    p[17],
                    p[18],
                    0.0,
                ],
            }
        };
        let source = Self::humanoid();
        Self {
            bones: bones.map(String::from).to_vec(),
            parts,
            contacts,
            brace: vec![
                (1, 14.0),
                (2, -8.0),
                (3, -40.0),
                (4, -55.0),
                (6, -40.0),
                (7, -55.0),
            ],
            face_up: source.face_up.into_iter().map(compact).collect(),
            face_down: source.face_down.into_iter().map(compact).collect(),
        }
    }

    /// Part 0 is on bone 0 with no parent; every later part has an earlier parent; at most
    /// 31 parts; every bone index in range; every key has one pitch per bone; each get-up's
    /// `at`s rise strictly, inside 0..1 and not at its ends.
    pub fn is_valid(&self) -> bool {
        let known = |bone: usize| bone < self.bones.len();
        self.parts
            .first()
            .is_some_and(|root| root.bone == 0 && root.parent.is_none())
            && self.parts.len() <= MAX_PARTS
            && self
                .parts
                .iter()
                .enumerate()
                .skip(1)
                .all(|(index, part)| part.parent.is_some_and(|parent| parent < index))
            && self.parts.iter().all(|part| known(part.bone))
            && self.contacts.iter().all(|contact| known(contact.bone))
            && self.brace.iter().all(|&(bone, _)| known(bone))
            && self
                .face_up
                .iter()
                .chain(&self.face_down)
                .all(|key| key.pitch.len() == self.bones.len())
            && [&self.face_up, &self.face_down]
                .into_iter()
                .all(|keys| rising_within_the_rise(keys))
    }

    /// Avian collision layers of a part as `(membership, filter)` bits: bit 0 is the world,
    /// bit `i + 1` part `i`. A part meets the world and every part but itself, its parent,
    /// its children, its siblings, its grandparent and grandchildren; arms ignore the torso.
    pub fn layers(&self, part: usize) -> (u32, u32) {
        let index = part;
        let parent = self.parts[index].parent;
        let torso = |i: usize| self.parts[i].kind == PartKind::Torso;
        let arm = |i: usize| self.parts[i].kind == PartKind::Arm;
        let mut filter = 1;
        for (other, part) in self.parts.iter().enumerate() {
            let neighbour = parent == Some(other) || part.parent == Some(index);
            let two_away = parent.is_some() && parent == part.parent
                || parent.and_then(|p| self.parts[p].parent) == Some(other)
                || part.parent.and_then(|p| self.parts[p].parent) == Some(index);
            let arms_torso = (torso(index) && arm(other)) || (torso(other) && arm(index));
            if index != other && !neighbour && !two_away && !arms_torso {
                filter |= 1 << (other + 1);
            }
        }
        (1 << (index + 1), filter)
    }
}

/// The rise's start and end are implicit keys: one at either, or two at the same `at`,
/// would leave a span of no length to blend over.
fn rising_within_the_rise(keys: &[GetUpKey]) -> bool {
    let mut previous = 0.0;
    keys.iter().all(|key| {
        let rises = key.at > previous && key.at < 1.0;
        previous = key.at;
        rises
    })
}

fn ball(swing: f32, twist: f32) -> JointLimit {
    JointLimit::Ball { swing, twist }
}

fn hinge(min: f32, max: f32) -> JointLimit {
    JointLimit::Hinge { min, max }
}

/// A box centred `y` along its bone.
fn cuboid(
    bone: usize,
    parent: Option<usize>,
    y: f32,
    size: [f32; 3],
    limit: JointLimit,
    kind: PartKind,
) -> RagdollPart {
    RagdollPart {
        bone,
        parent,
        center: [0.0, y, 0.0],
        shape: PartShape::Box { size },
        limit,
        kind,
    }
}

/// A capsule running `length` along its bone from the bone's head.
fn limb(
    bone: usize,
    parent: usize,
    length: f32,
    radius: f32,
    limit: JointLimit,
    kind: PartKind,
) -> RagdollPart {
    RagdollPart {
        bone,
        parent: Some(parent),
        center: [0.0, length / 2.0, 0.0],
        shape: PartShape::Capsule { radius, length },
        limit,
        kind,
    }
}

/// The humanoid's get-up stage by anatomy, in degrees; the pairs are left and right.
#[derive(Clone, Copy)]
struct Stage {
    at: f32,
    hips: f32,
    spine: f32,
    thigh: [f32; 2],
    knee: [f32; 2],
    ankle: [f32; 2],
    arm: [f32; 2],
    elbow: [f32; 2],
}

impl Stage {
    /// One pitch per humanoid bone; the spine's bend is shared by its two bones and
    /// half undone by the neck and head.
    fn key(self) -> GetUpKey {
        let pitch = (0..19)
            .map(|bone| match bone {
                0 => self.hips,
                1 | 2 => self.spine * 0.5,
                3 | 4 => -self.spine * 0.25,
                6 => self.arm[0],
                10 => self.arm[1],
                7 => self.elbow[0],
                11 => self.elbow[1],
                13 => self.thigh[0],
                16 => self.thigh[1],
                14 => self.knee[0],
                17 => self.knee[1],
                15 => self.ankle[0],
                18 => self.ankle[1],
                _ => 0.0,
            })
            .collect();
        GetUpKey { at: self.at, pitch }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_humanoid_is_valid_and_has_twelve_parts_on_nineteen_bones() {
        let body = RagdollBody::humanoid();
        assert!(body.is_valid());
        assert_eq!(body.parts.len(), 12);
        assert_eq!(body.bones.len(), 19);
        assert_eq!(body.bones[0], "hips");
        assert_eq!(body.contacts.len(), 4);
        assert!(body.contacts[2].foot && body.contacts[3].foot);
        assert_eq!(body.brace.len(), 8);
        assert_eq!(body.face_up.len(), 3);
        assert_eq!(body.face_down.len(), 3);
    }

    #[test]
    fn the_humanoid_pitches_follow_the_anatomical_table() {
        let body = RagdollBody::humanoid();
        let pitch = &body.face_down[0].pitch;
        for (bone, degrees) in [
            (0, 74.0),
            (1, -4.0),
            (2, -4.0),
            (3, 2.0),
            (4, 2.0),
            (13, -10.0),
            (14, 35.0),
            (7, -78.0),
            (5, 0.0),
        ] {
            assert_eq!(pitch[bone], degrees, "bone {bone}");
        }
        // The shared crouch.
        assert_eq!(body.face_up[2], body.face_down[2]);
    }

    #[test]
    fn the_compact_humanoid_is_valid_and_carries_its_animated_root() {
        let body = RagdollBody::compact_humanoid();
        assert!(body.is_valid());
        assert_eq!(body.bones.len(), 16);
        assert_eq!(body.bones[0], "Hips");
        assert_eq!(body.bones[15], "Root");
        assert!(body.parts.iter().all(|part| part.bone != 15));
    }

    #[test]
    fn a_malformed_body_is_invalid() {
        let faults: [fn(&mut RagdollBody); 6] = [
            |body| body.parts[0].parent = Some(1),
            |body| body.parts[0].bone = 1,
            |body| body.parts[5].parent = Some(9),
            |body| body.contacts[0].bone = 19,
            |body| {
                body.face_up[0].pitch.pop();
            },
            |body| body.parts.resize(32, body.parts[1].clone()),
        ];
        for (index, fault) in faults.into_iter().enumerate() {
            let mut body = RagdollBody::humanoid();
            fault(&mut body);
            assert!(!body.is_valid(), "fault {index}");
        }
    }

    #[test]
    fn get_up_keys_must_rise_strictly_inside_the_rise() {
        // The humanoid's keys are at 0.25, 0.52 and 0.76.
        for (key, at) in [(0, 0.0), (2, 1.0), (1, 0.25), (1, 0.1), (0, f32::NAN)] {
            let humanoid = RagdollBody::humanoid();
            let mut face_up = humanoid.clone();
            face_up.face_up[key].at = at;
            assert!(!face_up.is_valid(), "face up key {key} at {at}");
            let mut face_down = humanoid;
            face_down.face_down[key].at = at;
            assert!(!face_down.is_valid(), "face down key {key} at {at}");
        }
    }

    #[test]
    fn layers_skip_neighbours_two_away_and_arms_on_the_torso() {
        let body = RagdollBody::humanoid();
        // The hips meet the world and the head only.
        assert_eq!(body.layers(0), (2, 17));
        // A shin meets all but itself, its thigh and the hips.
        assert_eq!(body.layers(9), (1024, 6653));
    }
}
