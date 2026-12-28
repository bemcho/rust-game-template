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

/// No key is free for an action that the file does not name, and `holder` has its default.
struct NoPlace {
    unnamed: usize,
    holder: usize,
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

    /// Starts from the defaults, takes the stored keys by action name and returns a warning for each
    /// thing it could not take. Swaps are not applied here: the stored keys are judged together,
    /// once all are in. They win over the default of an action that the file does not name, as long
    /// as another default is free for that.
    pub fn load(&mut self, stored: &[(String, K)]) -> Vec<String> {
        self.reset(None);
        let mut warnings = Vec::new();
        let mut named = vec![false; self.defs.len()];
        for (name, key) in stored {
            let Some(i) = self.defs.iter().position(|def| def.name == *name) else {
                warnings.push(format!("settings: keys.{name}: no such action; ignored"));
                continue;
            };
            if is_reserved(&self.reserved, self.defs[i].action, *key) {
                warnings.push(format!(
                    "settings: keys.{name}: the key is reserved; ignored"
                ));
                continue;
            }
            self.keys[i] = *key;
            named[i] = true;
        }
        // This ends: every round but the last puts at least one stored key back to its default,
        // and none ever leaves that again.
        loop {
            self.settle_named(&named, &mut warnings);
            match self.place_unnamed(&named) {
                Ok(moves) => {
                    warnings.extend(moves);
                    return warnings;
                }
                Err(NoPlace { unnamed, holder }) => {
                    warnings.push(format!(
                        "settings: keys.{0} has the default key of keys.{1}, and no other default \
                         key is free for that; using the default for keys.{0}",
                        self.defs[holder].name, self.defs[unnamed].name
                    ));
                    self.keys[holder] = self.defs[holder].default;
                }
            }
        }
    }

    /// Resets each scope in which two stored keys clash. A reset can introduce a clash with
    /// another scope, so all pairs are revisited until none remain.
    fn settle_named(&mut self, named: &[bool], warnings: &mut Vec<String>) {
        while let Some((i, other)) = (0..self.defs.len()).filter(|&i| named[i]).find_map(|i| {
            self.holders(i, self.keys[i])
                .find(|&other| named[other])
                .map(|other| (i, other))
        }) {
            let group = self.defs[i]
                .shared_scope(&self.defs[other])
                .expect("conflicting scopes");
            warnings.push(format!(
                "settings: keys.{} and keys.{} share a key in group {group:?}; \
                 using the defaults for that group",
                self.defs[i].name, self.defs[other].name
            ));
            for (def, key) in self.defs.iter().zip(&mut self.keys) {
                if def.scopes().any(|scope| scope == group) {
                    *key = def.default;
                }
            }
        }
    }

    /// Gives each action that the file does not name its default key or, where a stored key has
    /// that, a free default of an action it shares a scope with, that of the holder first.
    /// Returns a warning for each one moved.
    fn place_unnamed(&mut self, named: &[bool]) -> Result<Vec<String>, NoPlace> {
        let unnamed = || (0..named.len()).filter(|&i| !named[i]);
        for i in unnamed() {
            self.keys[i] = self.defs[i].default;
        }
        let mut warnings = Vec::new();
        for i in unnamed() {
            let Some(holder) = self.holders(i, self.keys[i]).next() else {
                continue;
            };
            let from = std::iter::once(holder)
                .chain(0..self.defs.len())
                .filter(|&other| self.defs[i].shared_scope(&self.defs[other]).is_some())
                .find(|&other| self.is_free_for(i, self.defs[other].default))
                .ok_or(NoPlace { unnamed: i, holder })?;
            self.keys[i] = self.defs[from].default;
            warnings.push(format!(
                "settings: keys.{} has the default key of keys.{1}; \
                 keys.{1} takes the default key of keys.{2}",
                self.defs[holder].name, self.defs[i].name, self.defs[from].name
            ));
        }
        Ok(warnings)
    }

    fn is_free_for(&self, i: usize, key: K) -> bool {
        !is_reserved(&self.reserved, self.defs[i].action, key)
            && self.holders(i, key).next().is_none()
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
    fn a_new_action_goes_past_a_place_that_is_taken_to_the_next() {
        let mut table = table();
        // Crouch is new, Interact has its key and Jump has that of Interact.
        let warnings = table.load(&stored(&[("jump", 'e'), ("interact", 'c')]));
        assert_eq!(keys(&table), ['e', ' ', 'c', 'w']);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].ends_with("keys.crouch takes the default key of keys.jump"));
    }

    #[test]
    fn an_action_whose_stored_key_is_reserved_makes_room_like_a_new_one() {
        let mut table = table();
        let warnings = table.load(&stored(&[("jump", 'c'), ("crouch", '!')]));
        assert_eq!(keys(&table), ['c', ' ', 'e', 'w']);
        assert_eq!(warnings.len(), 2, "{warnings:?}");
    }

    #[test]
    fn only_the_holder_goes_back_where_a_new_action_finds_no_place() {
        let mut table = digit_table();
        // The default that Roll forward leaves is reserved for it, so Interact cannot have it.
        let warnings = table.load(&stored(&[("roll.forward", 'f'), ("jump", 'j')]));
        assert_eq!(table.binding(RollForward), Some('2'));
        assert_eq!(table.binding(Interact), Some('f'));
        assert_eq!(table.binding(Jump), Some('j'));
        assert_eq!(
            warnings,
            [
                "settings: keys.roll.forward has the default key of keys.interact, and no other \
                 default key is free for that; using the default for keys.roll.forward"
            ]
        );
    }

    #[test]
    fn a_new_action_finds_a_place_that_is_free_in_all_its_scopes() {
        let mut table = BindingTable::new(scoped_defs(), vec![]).unwrap();
        // Brake has the default of Jump in the vehicle, and W is free in both.
        let warnings = table.load(&stored(&[("walk", 'x'), ("jump", 'f'), ("drive", 'f')]));
        assert_eq!(keys(&table), ['x', 'f', 'f', ' ', 'w', 'm']);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
    }

    #[test]
    fn a_clash_in_one_scope_does_not_reset_the_other() {
        let mut table = BindingTable::new(scoped_defs(), vec![]).unwrap();
        let entries = [("walk", 'f'), ("jump", 'j'), ("drive", 'x'), ("brake", 'x')];
        let warnings = table.load(&stored(&entries));
        // Interact finds no place in both scopes, so Walk goes back, and Jump keeps its key.
        assert_eq!(keys(&table), ['w', 'j', 'w', ' ', 'f', 'm']);
        assert_eq!(warnings.len(), 2, "{warnings:?}");
    }

    #[test]
    fn two_stored_keys_on_a_new_actions_default_reset_their_group() {
        let mut table = table();
        let warnings = table.load(&stored(&[("jump", 'c'), ("interact", 'c')]));
        assert_eq!(keys(&table), [' ', 'c', 'e', 'w']);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("keys.jump and keys.interact share a key"));
    }

    #[test]
    fn a_new_action_prefers_the_place_that_the_holder_of_its_key_has_left() {
        let mut table = table();
        table.load(&stored(&[("jump", 'x'), ("interact", 'c')]));
        assert_eq!(keys(&table), ['x', 'e', 'c', 'w']);
    }

    #[test]
    fn a_new_action_takes_no_default_of_a_group_it_is_not_in() {
        let defs = vec![
            def(Drive, "drive.forward", "drive", 'w'),
            def(Jump, "jump", "", ' '),
            def(Crouch, "crouch", "", 'c'),
            def(Interact, "interact", "", 'e'),
        ];
        let mut table = BindingTable::new(defs, vec![]).unwrap();
        let file = [("drive.forward", 'x'), ("jump", 'e'), ("interact", 'c')];
        table.load(&stored(&file));
        assert_eq!(keys(&table), ['x', 'e', ' ', 'c']);
    }

    #[test]
    fn a_holder_that_goes_back_can_meet_another_stored_key() {
        let mut table = BindingTable::new(scoped_defs(), vec![]).unwrap();
        let warnings = table.load(&stored(&[("walk", 'f'), ("jump", 'w')]));
        assert_eq!(keys(&table), ['w', ' ', 'w', ' ', 'f', 'm']);
        assert_eq!(warnings.len(), 2, "{warnings:?}");
    }

    #[test]
    fn loading_forgets_what_was_rebound_before() {
        let mut table = table();
        table.rebind(Jump, 'j').unwrap();
        assert_eq!(
            table.load(&stored(&[("crouch", 'j')])),
            Vec::<String>::new()
        );
        assert_eq!(keys(&table), [' ', 'j', 'e', 'w']);
    }

    /// Every file that gives each action one of `choices` or does not name it.
    fn every_file(defs: &[ActionDef<Act, char>], choices: &[char]) -> Vec<Vec<(String, char)>> {
        defs.iter().fold(vec![vec![]], |files, def| {
            let with = |key: char| {
                files.iter().cloned().map(move |mut file: Vec<_>| {
                    file.push((def.name.clone(), key));
                    file
                })
            };
            let named: Vec<_> = choices.iter().flat_map(|&key| with(key)).collect();
            files.iter().cloned().chain(named).collect()
        })
    }

    fn assert_no_clash(table: &BindingTable<Act, char>, file: &[(String, char)]) {
        for (i, key) in keys(table).into_iter().enumerate() {
            assert_eq!(table.holders(i, key).next(), None, "{file:?}");
        }
    }

    #[test]
    fn every_file_ends_without_a_clash_and_what_is_written_back_reads_the_same() {
        let fresh = BindingTable::new(scoped_defs(), vec![Reservation::all('!')]).unwrap();
        for file in every_file(fresh.defs(), &['w', 'f', ' ', '!']) {
            let mut table = fresh.clone();
            table.load(&file);
            assert_no_clash(&table, &file);
            // The game writes a line for every action.
            let written: Vec<_> = table
                .bound()
                .map(|(def, key)| (def.name.clone(), key))
                .collect();
            let mut again = fresh.clone();
            assert_eq!(again.load(&written), Vec::<String>::new(), "{file:?}");
            assert_eq!(keys(&again), keys(&table), "{file:?}");
        }
    }

    #[test]
    fn in_one_group_a_new_action_never_costs_the_player_a_key() {
        for file in every_file(table().defs(), &[' ', 'c', 'e', 'x']) {
            let in_the_group = |name: &str| name != "drive.forward";
            let clashes = file.iter().enumerate().any(|(i, (name, key))| {
                in_the_group(name)
                    && file[..i]
                        .iter()
                        .any(|(other, taken)| in_the_group(other) && taken == key)
            });
            if clashes {
                continue;
            }
            let mut table = table();
            table.load(&file);
            for (def, key) in table.bound() {
                if let Some((_, wanted)) = file.iter().find(|(name, _)| *name == def.name) {
                    assert_eq!(key, *wanted, "{file:?}");
                }
            }
        }
    }

    #[test]
    fn loading_a_reserved_key_keeps_the_default() {
        let mut table = table();
        let warnings = table.load(&stored(&[("jump", '!'), ("crouch", 'x')]));
        assert_eq!(keys(&table), [' ', 'x', 'e', 'w']);
        assert_eq!(
            warnings,
            ["settings: keys.jump: the key is reserved; ignored"]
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
