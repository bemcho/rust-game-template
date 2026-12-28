//! Which key each action is bound to. Keys clash between actions sharing a conflict scope.

/// An action as the game declared it.
#[derive(Clone, Debug)]
pub(crate) struct ActionDef<A, K> {
    pub action: A,
    /// The stable name in the settings file.
    pub name: String,
    pub label: String,
    pub group: String,
    /// Additional conflict scopes, independent of the screen heading.
    pub extra_scopes: Vec<String>,
    pub default: K,
}

impl<A, K> ActionDef<A, K> {
    fn scopes(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.group.as_str()).chain(self.extra_scopes.iter().map(String::as_str))
    }

    fn shared_scope(&self, other: &Self) -> Option<&str> {
        self.scopes()
            .find(|scope| other.scopes().any(|other| *scope == other))
    }
}

/// An unconditional reservation has no exceptions.
#[derive(Clone, Debug)]
pub(crate) struct Reservation<A, K> {
    pub key: K,
    pub except: Vec<A>,
}

impl<A, K> Reservation<A, K> {
    pub fn all(key: K) -> Self {
        Self {
            key,
            except: Vec::new(),
        }
    }
}

/// Where a binding came from while a file is loaded. It only ever goes from an earlier one of
/// these to a later one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    Stored,
    /// The file gives no key that can be used.
    Default,
    /// Made room for a stored key.
    Moved,
    /// Back at its default with its whole scope, and stays there.
    Reset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RebindError {
    Reserved,
    Conflict,
    UnknownAction,
}

/// Every action has exactly one allowed key; actions sharing a scope have distinct keys.
#[derive(Clone, Debug)]
pub(crate) struct BindingTable<A, K> {
    defs: Vec<ActionDef<A, K>>,
    /// The key of each action, in the order of `defs`.
    keys: Vec<K>,
    reserved: Vec<Reservation<A, K>>,
}

impl<A: Copy + Eq, K: Copy + Eq> BindingTable<A, K> {
    /// The error names what the game declared wrongly.
    pub fn new(
        defs: Vec<ActionDef<A, K>>,
        reserved: Vec<Reservation<A, K>>,
    ) -> Result<Self, String> {
        for (i, def) in defs.iter().enumerate() {
            let earlier = &defs[..i];
            if earlier.iter().any(|other| other.name == def.name) {
                return Err(format!("two actions are named {}", def.name));
            }
            if let Some(other) = earlier.iter().find(|other| other.action == def.action) {
                return Err(format!(
                    "actions {} and {} are one action declared twice",
                    other.name, def.name
                ));
            }
            if let Some((other, scope)) = earlier
                .iter()
                .filter(|other| other.default == def.default)
                .find_map(|other| def.shared_scope(other).map(|scope| (other, scope)))
            {
                return Err(format!(
                    "actions {} and {} both default to the same key in group {scope:?}",
                    other.name, def.name
                ));
            }
            if is_reserved(&reserved, def.action, def.default) {
                return Err(format!("action {} defaults to a reserved key", def.name));
            }
        }
        let keys = defs.iter().map(|def| def.default).collect();
        Ok(Self {
            defs,
            keys,
            reserved,
        })
    }

    pub fn binding(&self, action: A) -> Option<K> {
        self.index_of(action).map(|i| self.keys[i])
    }

    /// For the menu, which only the `screen` feature has.
    #[cfg(any(test, feature = "screen"))]
    pub fn defs(&self) -> &[ActionDef<A, K>] {
        &self.defs
    }

    /// Each action with its key, in declaration order.
    pub fn bound(&self) -> impl Iterator<Item = (&ActionDef<A, K>, K)> {
        self.defs.iter().zip(self.keys.iter().copied())
    }

    /// Binds `key` to `action`, swapping with its unique conflicting holder,
    /// if both resulting bindings are allowed. Refused swaps change nothing.
    pub fn rebind(&mut self, action: A, key: K) -> Result<Option<A>, RebindError> {
        let i = self.index_of(action).ok_or(RebindError::UnknownAction)?;
        if is_reserved(&self.reserved, action, key) {
            return Err(RebindError::Reserved);
        }
        let holder = {
            let mut holders = self.holders(i, key);
            let holder = holders.next();
            if holders.next().is_some() {
                // A single swap cannot resolve two conflicting holders.
                return Err(RebindError::Conflict);
            }
            holder
        };
        if let Some(j) = holder {
            let old = self.keys[i];
            if is_reserved(&self.reserved, self.defs[j].action, old) {
                return Err(RebindError::Reserved);
            }
            if self.holders(j, old).any(|k| k != i) {
                // The recipient can have scopes that the requesting action does not.
                return Err(RebindError::Conflict);
            }
        }
        if let Some(j) = holder {
            self.keys[j] = self.keys[i];
        }
        self.keys[i] = key;
        Ok(holder.map(|j| self.defs[j].action))
    }

    /// Back to the default for one action, swapping as `rebind` does, or for all of them.
    /// Returns false when a single-action reset is refused.
    pub fn reset(&mut self, action: Option<A>) -> bool {
        match action {
            Some(action) => self
                .index_of(action)
                .is_some_and(|i| self.rebind(action, self.defs[i].default).is_ok()),
            None => {
                self.keys = self.defs.iter().map(|def| def.default).collect();
                true
            }
        }
    }

    /// Apply a set of staged bindings together, without intermediate swaps.
    /// The whole change is refused if its final state is invalid.
    pub fn set_bindings(&mut self, targets: &[(A, K)]) -> Result<(), RebindError> {
        let mut keys = self.keys.clone();
        for &(action, key) in targets {
            let i = self.index_of(action).ok_or(RebindError::UnknownAction)?;
            if is_reserved(&self.reserved, action, key) {
                return Err(RebindError::Reserved);
            }
            keys[i] = key;
        }
        for (i, def) in self.defs.iter().enumerate() {
            if self.defs[..i]
                .iter()
                .zip(&keys[..i])
                .any(|(other, key)| *key == keys[i] && def.shared_scope(other).is_some())
            {
                return Err(RebindError::Conflict);
            }
        }
        self.keys = keys;
        Ok(())
    }

    /// Takes the stored keys by action name and returns a warning for each thing it could not take.
    /// Swaps are not applied here: the stored keys are judged together, once all are in. A stored
    /// key wins over the default of an action that the file does not name. Expects a fresh table:
    /// a key already rebound counts in the clash check like a stored one.
    pub fn load(&mut self, stored: &[(String, K)]) -> Vec<String> {
        let mut warnings = Vec::new();
        let mut origins = vec![Origin::Default; self.defs.len()];
        for (name, key) in stored {
            let Some(i) = self.defs.iter().position(|def| def.name == *name) else {
                warnings.push(format!("settings: keys.{name}: no such action; ignored"));
                continue;
            };
            if is_reserved(&self.reserved, self.defs[i].action, *key) {
                warnings.push(format!(
                    "settings: keys.{name}: the key is reserved; using the default"
                ));
                self.keys[i] = self.defs[i].default;
                origins[i] = Origin::Default;
            } else {
                self.keys[i] = *key;
                origins[i] = Origin::Stored;
            }
        }
        // Ending one clash can make another, so all pairs are looked at again until none is left.
        // This ends: every step takes at least one action further along the order of `Origin`, and
        // none goes back. Two that are both `Reset` have their defaults, which never clash.
        while let Some((i, other)) = self.clash() {
            warnings.push(self.end_clash(i, other, &mut origins));
        }
        warnings
    }

    fn clash(&self) -> Option<(usize, usize)> {
        (0..self.defs.len())
            .find_map(|i| self.holders(i, self.keys[i]).next().map(|other| (i, other)))
    }

    /// Ends the clash of two actions and says how.
    fn end_clash(&mut self, i: usize, other: usize, origins: &mut [Origin]) -> String {
        let (stored, new) = match (origins[i], origins[other]) {
            (Origin::Stored, Origin::Default) => (i, other),
            (Origin::Default, Origin::Stored) => (other, i),
            _ => return self.reset_shared_scope(i, other, origins),
        };
        let (stored_name, new_name) = (&self.defs[stored].name, &self.defs[new].name);
        let place = self.defs[stored].default;
        if self.is_free_for(new, place) {
            self.keys[new] = place;
            origins[new] = Origin::Moved;
            return format!(
                "settings: keys.{stored_name} has the default key of keys.{new_name}; \
                 keys.{new_name} takes the default key of keys.{stored_name}"
            );
        }
        self.keys[stored] = place;
        origins[stored] = Origin::Default;
        format!(
            "settings: keys.{stored_name} has the default key of keys.{new_name}, and there is no \
             other place for that; using the default for keys.{stored_name}"
        )
    }

    fn is_free_for(&self, i: usize, key: K) -> bool {
        !is_reserved(&self.reserved, self.defs[i].action, key)
            && self.holders(i, key).next().is_none()
    }

    fn reset_shared_scope(&mut self, i: usize, other: usize, origins: &mut [Origin]) -> String {
        let group = self.defs[i]
            .shared_scope(&self.defs[other])
            .expect("conflicting scopes");
        for ((def, key), origin) in self.defs.iter().zip(&mut self.keys).zip(origins) {
            if def.scopes().any(|scope| scope == group) {
                *key = def.default;
                *origin = Origin::Reset;
            }
        }
        format!(
            "settings: keys.{} and keys.{} share a key in group {group:?}; \
             using the defaults for that group",
            self.defs[i].name, self.defs[other].name
        )
    }

    fn index_of(&self, action: A) -> Option<usize> {
        self.defs.iter().position(|def| def.action == action)
    }

    /// The other actions sharing a scope with action `i` that have `key`.
    fn holders(&self, i: usize, key: K) -> impl Iterator<Item = usize> + '_ {
        (0..self.defs.len()).filter(move |&j| {
            j != i && self.keys[j] == key && self.defs[i].shared_scope(&self.defs[j]).is_some()
        })
    }
}

fn is_reserved<A: Eq, K: Eq>(reserved: &[Reservation<A, K>], action: A, key: K) -> bool {
    reserved
        .iter()
        .any(|rule| rule.key == key && !rule.except.contains(&action))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Act {
        Jump,
        Crouch,
        Interact,
        Walk,
        Drive,
        Brake,
        Map,
        RollForward,
        RollBack,
    }
    use Act::*;

    fn def(action: Act, name: &str, group: &str, default: char) -> ActionDef<Act, char> {
        ActionDef {
            action,
            name: name.into(),
            label: name.into(),
            group: group.into(),
            extra_scopes: vec![],
            default,
        }
    }

    /// Jump, crouch and interact share the unnamed group; `!` is reserved.
    fn table() -> BindingTable<Act, char> {
        let defs = vec![
            def(Jump, "jump", "", ' '),
            def(Crouch, "crouch", "", 'c'),
            def(Interact, "interact", "", 'e'),
            def(Drive, "drive.forward", "drive", 'w'),
        ];
        BindingTable::new(defs, vec![Reservation::all('!')]).unwrap()
    }

    fn keys(table: &BindingTable<Act, char>) -> Vec<char> {
        table.bound().map(|(_, key)| key).collect()
    }

    fn stored(entries: &[(&str, char)]) -> Vec<(String, char)> {
        entries
            .iter()
            .map(|&(name, key)| (name.to_string(), key))
            .collect()
    }

    #[test]
    fn a_new_table_binds_the_defaults_in_declaration_order() {
        let table = table();
        let names: Vec<&str> = table.bound().map(|(def, _)| def.name.as_str()).collect();
        assert_eq!(names, ["jump", "crouch", "interact", "drive.forward"]);
        assert_eq!(keys(&table), [' ', 'c', 'e', 'w']);
        assert_eq!(table.defs().len(), 4);
        assert_eq!(table.defs()[0].label, "jump");
        assert_eq!(table.binding(Crouch), Some('c'));
        assert_eq!(table.binding(Walk), None);
    }

    #[test]
    fn new_refuses_a_repeated_name() {
        let defs = vec![def(Jump, "jump", "a", ' '), def(Crouch, "jump", "b", 'c')];
        let error = BindingTable::new(defs, vec![]).unwrap_err();
        assert_eq!(error, "two actions are named jump");
    }

    #[test]
    fn new_refuses_equal_defaults_in_one_group_but_allows_them_across_groups() {
        let defs = vec![def(Jump, "jump", "", ' '), def(Crouch, "crouch", "", ' ')];
        let error = BindingTable::new(defs, vec![]).unwrap_err();
        assert_eq!(
            error,
            "actions jump and crouch both default to the same key in group \"\""
        );

        let defs = vec![
            def(Walk, "walk.forward", "walk", 'w'),
            def(Drive, "drive.forward", "drive", 'w'),
        ];
        assert!(BindingTable::new(defs, vec![]).is_ok());
    }

    #[test]
    fn new_refuses_a_repeated_action() {
        let defs = vec![def(Jump, "jump", "", ' '), def(Jump, "leap", "air", 'l')];
        let error = BindingTable::new(defs, vec![]).unwrap_err();
        assert_eq!(error, "actions jump and leap are one action declared twice");
    }

    #[test]
    fn new_refuses_a_reserved_default() {
        let defs = vec![def(Jump, "jump", "", '!')];
        let error = BindingTable::new(defs, vec![Reservation::all('!')]).unwrap_err();
        assert_eq!(error, "action jump defaults to a reserved key");
    }

    #[test]
    fn rebinding_to_a_free_key_binds_it() {
        let mut table = table();
        assert_eq!(table.rebind(Jump, 'j'), Ok(None));
        assert_eq!(keys(&table), ['j', 'c', 'e', 'w']);
    }

    #[test]
    fn rebinding_an_action_to_its_own_key_changes_nothing() {
        let mut table = table();
        assert_eq!(table.rebind(Jump, ' '), Ok(None));
        assert_eq!(keys(&table), [' ', 'c', 'e', 'w']);
    }

    #[test]
    fn rebinding_to_a_used_key_in_the_group_swaps() {
        let mut table = table();
        assert_eq!(table.rebind(Crouch, ' '), Ok(Some(Jump)));
        assert_eq!(table.binding(Jump), Some('c'));
        assert_eq!(table.binding(Crouch), Some(' '));
    }

    #[test]
    fn a_key_used_in_another_group_is_allowed_without_a_swap() {
        let mut table = table();
        assert_eq!(table.rebind(Jump, 'w'), Ok(None));
        assert_eq!(keys(&table), ['w', 'c', 'e', 'w']);
    }

    #[test]
    fn a_reserved_key_is_refused_and_nothing_changes() {
        let mut table = table();
        assert_eq!(table.rebind(Jump, '!'), Err(RebindError::Reserved));
        assert_eq!(keys(&table), [' ', 'c', 'e', 'w']);
    }

    #[test]
    fn an_unknown_action_cannot_be_rebound_or_reset() {
        let mut table = table();
        assert_eq!(table.rebind(Walk, 'k'), Err(RebindError::UnknownAction));
        table.rebind(Jump, 'j').unwrap();
        table.reset(Some(Walk));
        assert_eq!(keys(&table), ['j', 'c', 'e', 'w']);
    }

    #[test]
    fn reset_one_swaps_back_with_the_holder_of_its_default() {
        let mut table = table();
        table.rebind(Jump, 'j').unwrap();
        table.rebind(Crouch, ' ').unwrap();
        table.reset(Some(Jump));
        assert_eq!(keys(&table), [' ', 'j', 'e', 'w']);
    }

    #[test]
    fn reset_all_restores_every_default() {
        let mut table = table();
        table.rebind(Crouch, ' ').unwrap();
        table.rebind(Drive, 'd').unwrap();
        table.reset(None);
        assert_eq!(keys(&table), [' ', 'c', 'e', 'w']);
    }

    #[test]
    fn loading_swapped_keys_is_not_a_conflict() {
        let mut table = table();
        let warnings = table.load(&stored(&[("jump", 'c'), ("crouch", ' ')]));
        assert_eq!(warnings, Vec::<String>::new());
        assert_eq!(keys(&table), ['c', ' ', 'e', 'w']);
    }

    #[test]
    fn loading_a_conflict_resets_that_group() {
        let mut table = table();
        let warnings = table.load(&stored(&[
            ("jump", 'x'),
            ("crouch", 'x'),
            ("interact", 'x'),
            ("drive.forward", 'x'),
        ]));
        assert_eq!(keys(&table), [' ', 'c', 'e', 'x']);
        assert_eq!(
            warnings,
            [
                "settings: keys.jump and keys.crouch share a key in group \"\"; \
              using the defaults for that group"
            ]
        );
    }

    #[test]
    fn loading_clashes_in_two_groups_resets_both() {
        let mut table = table();
        table.defs.push(def(Walk, "walk.forward", "drive", 's'));
        table.keys.push('s');
        let warnings = table.load(&stored(&[
            ("jump", 'x'),
            ("crouch", 'x'),
            ("drive.forward", 'y'),
            ("walk.forward", 'y'),
        ]));
        assert_eq!(keys(&table), [' ', 'c', 'e', 'w', 's']);
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[0].contains("group \"\""), "{warnings:?}");
        assert!(warnings[1].contains("group \"drive\""), "{warnings:?}");
    }

    #[test]
    fn a_stored_key_wins_over_the_default_of_an_action_the_file_does_not_name() {
        let mut table = table();
        // The file was written before there was a crouch.
        let warnings = table.load(&stored(&[("jump", ' '), ("interact", 'c')]));
        assert_eq!(keys(&table), [' ', 'e', 'c', 'w']);
        assert_eq!(
            warnings,
            [
                "settings: keys.interact has the default key of keys.crouch; \
                 keys.crouch takes the default key of keys.interact"
            ]
        );
    }

    #[test]
    fn a_new_action_stays_when_its_other_place_is_taken() {
        let mut table = table();
        // Crouch is new, Interact has its key and Jump has that of Interact.
        let warnings = table.load(&stored(&[("jump", 'e'), ("interact", 'c')]));
        assert_eq!(keys(&table), ['e', 'c', ' ', 'w']);
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[0].contains("using the default for keys.interact"));
        assert!(warnings[1].contains("keys.interact takes the default key of keys.jump"));
    }

    #[test]
    fn a_new_action_is_not_moved_to_a_key_reserved_for_another() {
        let mut table = digit_table();
        let warnings = table.load(&stored(&[("roll.forward", 'f')]));
        assert_eq!(table.binding(RollForward), Some('2'));
        assert_eq!(table.binding(Interact), Some('f'));
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("using the default for keys.roll.forward"));
    }

    #[test]
    fn a_new_action_is_not_moved_to_a_key_that_one_of_its_scopes_has() {
        let mut table = BindingTable::new(scoped_defs(), vec![]).unwrap();
        // Interact counts in both scopes, and in the other one Drive has the default of Walk.
        let warnings = table.load(&stored(&[("walk", 'f')]));
        assert_eq!(keys(&table), ['w', ' ', 'w', ' ', 'f', 'm']);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("using the default for keys.walk"));
    }

    #[test]
    fn two_stored_keys_that_meet_reset_their_group_beside_a_new_action() {
        let mut table = table();
        let warnings = table.load(&stored(&[("jump", 'x'), ("interact", 'x')]));
        assert_eq!(keys(&table), [' ', 'c', 'e', 'w']);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("using the defaults for that group"));
    }

    #[test]
    fn every_file_ends_without_a_clash_and_is_read_the_same_again() {
        let choices = [None, Some(' '), Some('c'), Some('e'), Some('x'), Some('!')];
        let names = ["jump", "crouch", "interact"];
        for number in 0..choices.len().pow(3) {
            let entries: Vec<_> = names
                .iter()
                .enumerate()
                .filter_map(|(place, name)| {
                    let choice = number / choices.len().pow(place as u32) % choices.len();
                    choices[choice].map(|key| (*name, key))
                })
                .collect();
            let mut first = table();
            first.load(&stored(&entries));
            assert_eq!(first.clash(), None, "{entries:?}");
            let mut again = table();
            again.load(&stored(&entries));
            assert_eq!(keys(&again), keys(&first), "{entries:?}");
            // What the game writes back names every action.
            let written: Vec<_> = first
                .bound()
                .map(|(def, key)| (def.name.clone(), key))
                .collect();
            let mut rewritten = table();
            assert_eq!(rewritten.load(&written), Vec::<String>::new());
            assert_eq!(keys(&rewritten), keys(&first), "{entries:?}");
        }
    }

    #[test]
    fn loading_a_reserved_key_keeps_the_default() {
        let mut table = table();
        let warnings = table.load(&stored(&[("jump", '!'), ("crouch", 'x')]));
        assert_eq!(keys(&table), [' ', 'x', 'e', 'w']);
        assert_eq!(
            warnings,
            ["settings: keys.jump: the key is reserved; using the default"]
        );
    }

    #[test]
    fn loading_an_unknown_name_warns_and_ignores_it() {
        let mut table = table();
        let warnings = table.load(&stored(&[("fly", 'f'), ("jump", 'j')]));
        assert_eq!(keys(&table), ['j', 'c', 'e', 'w']);
        assert_eq!(warnings, ["settings: keys.fly: no such action; ignored"]);
    }

    /// Mutually exclusive movement scopes, with two actions active in both.
    fn scoped_defs() -> Vec<ActionDef<Act, char>> {
        let mut interact = def(Interact, "interact", "On foot", 'f');
        interact.extra_scopes.push("In a vehicle".into());
        let mut map = def(Map, "map", "View", 'm');
        map.extra_scopes = vec!["On foot".into(), "In a vehicle".into()];
        vec![
            def(Walk, "walk", "On foot", 'w'),
            def(Jump, "jump", "On foot", ' '),
            def(Drive, "drive", "In a vehicle", 'w'),
            def(Brake, "brake", "In a vehicle", ' '),
            interact,
            map,
        ]
    }

    #[test]
    fn overlapping_scopes_reject_duplicate_defaults_but_keep_shared_movement() {
        let defs = scoped_defs();
        assert!(BindingTable::new(defs.clone(), vec![]).is_ok());
        for (action, key) in [(Interact, 'w'), (Map, 'w'), (Map, 'f')] {
            let mut defs = defs.clone();
            defs.iter_mut()
                .find(|def| def.action == action)
                .unwrap()
                .default = key;
            assert!(BindingTable::new(defs, vec![]).is_err());
        }
        // Two different display groups can also share an extra-only scope.
        let mut defs = scoped_defs();
        defs[4].extra_scopes = vec!["common".into()];
        defs[5].extra_scopes = vec!["common".into()];
        defs[5].default = 'f';
        assert!(BindingTable::new(defs, vec![]).is_err());
    }

    #[test]
    fn overlapping_swaps_work_in_both_directions_when_safe() {
        let mut table = BindingTable::new(scoped_defs(), vec![]).unwrap();
        let original = keys(&table);
        // W has two conflicting holders; the reverse swap would also clash.
        for (action, key) in [(Interact, 'w'), (Walk, 'f'), (Drive, 'f'), (Map, ' ')] {
            assert_eq!(table.rebind(action, key), Err(RebindError::Conflict));
            assert_eq!(keys(&table), original);
        }
        for (other, moved) in [(Walk, Drive), (Drive, Walk)] {
            let mut table = table.clone();
            table.rebind(moved, 'z').unwrap();
            assert_eq!(table.rebind(Interact, 'w'), Ok(Some(other)));
            assert_eq!(table.binding(other), Some('f'));
            assert_eq!(table.rebind(other, 'w'), Ok(Some(Interact)));
            assert_eq!(table.binding(Interact), Some('f'));
            assert_eq!(table.binding(moved), Some('z'));
        }
        assert_eq!(table.rebind(Map, 'f'), Ok(Some(Interact)));
        assert_eq!(table.binding(Interact), Some('m'));
    }

    #[test]
    fn reset_one_obeys_overlapping_scopes_and_reset_all_restores_defaults() {
        let mut table = BindingTable::new(scoped_defs(), vec![]).unwrap();
        table.rebind(Drive, 'z').unwrap();
        table.rebind(Interact, 'w').unwrap();
        assert!(table.reset(Some(Interact)));
        assert_eq!(table.binding(Walk), Some('w'));
        assert_eq!(table.binding(Interact), Some('f'));
        // Resetting Drive to W now is independent of Walk.
        assert!(table.reset(Some(Drive)));
        table.rebind(Interact, 'z').unwrap();
        table.rebind(Walk, 'f').unwrap();
        table.rebind(Drive, 'f').unwrap();
        let before = keys(&table);
        assert!(!table.reset(Some(Interact)));
        assert_eq!(keys(&table), before);
        assert!(table.reset(None));
        assert_eq!(keys(&table), ['w', ' ', 'w', ' ', 'f', 'm']);
    }

    #[test]
    fn loading_overlapping_clashes_resets_shared_scopes_until_valid() {
        let mut table = BindingTable::new(scoped_defs(), vec![]).unwrap();
        // Foot clash resets Interact to F, creating a second clash in the
        // vehicle scope with Drive. The reset must revisit earlier pairs.
        let warnings = table.load(&stored(&[
            ("walk", 'x'),
            ("interact", 'x'),
            ("drive", 'f'),
            ("map", 'q'),
        ]));
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert_eq!(keys(&table), ['w', ' ', 'w', ' ', 'f', 'm']);
        let mut table = BindingTable::new(scoped_defs(), vec![]).unwrap();
        assert!(
            table
                .load(&stored(&[("walk", 'x'), ("drive", 'x'), ("map", 'q')]))
                .is_empty()
        );
        assert_eq!(keys(&table), ['x', ' ', 'x', ' ', 'f', 'q']);
    }

    fn digit_table() -> BindingTable<Act, char> {
        let mut defs = scoped_defs();
        defs.push(def(RollForward, "roll.forward", "On foot", '2'));
        defs.push(def(RollBack, "roll.back", "On foot", '3'));
        BindingTable::new(
            defs,
            vec![
                Reservation {
                    key: '2',
                    except: vec![RollForward],
                },
                Reservation {
                    key: '3',
                    except: vec![RollBack],
                },
                Reservation::all('!'),
            ],
        )
        .unwrap()
    }

    #[test]
    fn reservations_exempt_only_the_named_actions_including_swap_and_reset() {
        let mut table = digit_table();
        assert_eq!(table.binding(RollForward), Some('2'));
        assert_eq!(table.binding(RollBack), Some('3'));
        for action in [Walk, Drive, Interact, Map, RollBack] {
            assert_eq!(table.rebind(action, '2'), Err(RebindError::Reserved));
        }
        assert_eq!(table.rebind(RollForward, '3'), Err(RebindError::Reserved));
        // The recipient of the swapped-out key must also be allowed to use it.
        let before = keys(&table);
        assert_eq!(table.rebind(RollForward, 'f'), Err(RebindError::Reserved));
        assert_eq!(keys(&table), before);
        table.rebind(RollForward, 'z').unwrap();
        assert!(table.reset(Some(RollForward)));
        assert_eq!(table.binding(RollForward), Some('2'));
        assert_eq!(table.rebind(RollBack, '3'), Ok(None));
    }

    #[test]
    fn loading_reservations_keeps_exempt_defaults_and_rejects_others() {
        let mut table = digit_table();
        let warnings = table.load(&stored(&[
            ("roll.forward", '2'),
            ("roll.back", '3'),
            ("walk", '2'),
            ("drive", '3'),
            ("map", 'q'),
        ]));
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert_eq!(keys(&table), ['w', ' ', 'w', ' ', 'f', 'q', '2', '3']);
        let mut table = digit_table();
        assert!(
            table
                .load(&stored(&[("roll.forward", '2'), ("roll.back", '3')]))
                .is_empty()
        );
    }

    #[test]
    fn an_invalid_staged_batch_leaves_every_binding_untouched() {
        let mut table = digit_table();
        let original = keys(&table);
        assert_eq!(
            table.set_bindings(&[(Walk, 'x'), (Map, '2')]),
            Err(RebindError::Reserved)
        );
        assert_eq!(keys(&table), original);
        assert_eq!(
            table.set_bindings(&[(Walk, 'x'), (Interact, 'w')]),
            Err(RebindError::Conflict)
        );
        assert_eq!(keys(&table), original);
    }

    #[test]
    fn an_unconditional_reservation_cannot_be_exempted() {
        for reserved in [
            vec![
                Reservation::all('2'),
                Reservation {
                    key: '2',
                    except: vec![RollForward],
                },
            ],
            vec![
                Reservation {
                    key: '2',
                    except: vec![RollForward],
                },
                Reservation::all('2'),
            ],
        ] {
            assert!(
                BindingTable::new(
                    vec![def(RollForward, "roll.forward", "On foot", '2')],
                    reserved,
                )
                .is_err()
            );
        }
        assert!(
            BindingTable::new(
                vec![def(RollBack, "roll.back", "On foot", '2')],
                vec![Reservation {
                    key: '2',
                    except: vec![RollForward]
                }],
            )
            .is_err()
        );
    }

    #[test]
    fn applying_targets_one_at_a_time_reproduces_any_permutation() {
        let defs = vec![
            def(Jump, "a", "", '1'),
            def(Crouch, "b", "", '2'),
            def(Interact, "c", "", '3'),
        ];
        let original = BindingTable::new(defs, vec![]).unwrap();
        for targets in [
            ['1', '2', '3'],
            ['1', '3', '2'],
            ['2', '1', '3'],
            ['2', '3', '1'],
            ['3', '1', '2'],
            ['3', '2', '1'],
        ] {
            let mut table = original.clone();
            for (action, key) in [Jump, Crouch, Interact].into_iter().zip(targets) {
                table.rebind(action, key).unwrap();
            }
            assert_eq!(keys(&table), targets);
        }
    }
}
