//! Which key each action is bound to. Keys clash only between actions of one group.

/// An action as the game declared it.
#[derive(Clone, Debug)]
pub(crate) struct ActionDef<A, K> {
    pub action: A,
    /// The stable name in the settings file.
    pub name: String,
    pub label: String,
    pub group: String,
    pub default: K,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RebindError {
    Reserved,
    UnknownAction,
}

/// Every action has exactly one key, no two in a group share one, and none has a reserved key.
#[derive(Clone, Debug)]
pub(crate) struct BindingTable<A, K> {
    defs: Vec<ActionDef<A, K>>,
    /// The key of each action, in the order of `defs`.
    keys: Vec<K>,
    reserved: Vec<K>,
}

impl<A: Copy + Eq, K: Copy + Eq> BindingTable<A, K> {
    /// The error names what the game declared wrongly.
    pub fn new(defs: Vec<ActionDef<A, K>>, reserved: Vec<K>) -> Result<Self, String> {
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
            if let Some(other) = earlier
                .iter()
                .find(|other| other.group == def.group && other.default == def.default)
            {
                return Err(format!(
                    "actions {} and {} both default to the same key in group {:?}",
                    other.name, def.name, def.group
                ));
            }
            if reserved.contains(&def.default) {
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

    /// Binds `key` to `action`. Returns the action of the same group that had it, which now has
    /// `action`'s old key.
    pub fn rebind(&mut self, action: A, key: K) -> Result<Option<A>, RebindError> {
        let i = self.index_of(action).ok_or(RebindError::UnknownAction)?;
        if self.reserved.contains(&key) {
            return Err(RebindError::Reserved);
        }
        Ok(self.swap_in(i, key))
    }

    /// Back to the default for one action, swapping as `rebind` does, or for all of them.
    pub fn reset(&mut self, action: Option<A>) {
        match action {
            Some(action) => {
                if let Some(i) = self.index_of(action) {
                    self.swap_in(i, self.defs[i].default);
                }
            }
            None => self.keys = self.defs.iter().map(|def| def.default).collect(),
        }
    }

    /// Takes the stored keys by action name and returns a warning for each thing it could not take.
    /// Swaps are not applied here: the stored keys are judged together, once all are in. Expects a
    /// fresh table: a key already rebound counts in the clash check like a stored one.
    pub fn load(&mut self, stored: &[(String, K)]) -> Vec<String> {
        let mut warnings = Vec::new();
        for (name, key) in stored {
            let Some(i) = self.defs.iter().position(|def| def.name == *name) else {
                warnings.push(format!("settings: keys.{name}: no such action; ignored"));
                continue;
            };
            if self.reserved.contains(key) {
                warnings.push(format!(
                    "settings: keys.{name}: the key is reserved; using the default"
                ));
            } else {
                self.keys[i] = *key;
            }
        }
        // Defaults never clash within a group, so each clashing group is reset and warned once.
        for i in 0..self.defs.len() {
            let Some(other) = self.holder(i, self.keys[i]) else {
                continue;
            };
            let group = &self.defs[i].group;
            warnings.push(format!(
                "settings: keys.{} and keys.{} share a key in group {group:?}; \
                 using the defaults for that group",
                self.defs[i].name, self.defs[other].name
            ));
            for (def, key) in self.defs.iter().zip(&mut self.keys) {
                if def.group == *group {
                    *key = def.default;
                }
            }
        }
        warnings
    }

    fn index_of(&self, action: A) -> Option<usize> {
        self.defs.iter().position(|def| def.action == action)
    }

    /// The other action in the group of action `i` that has `key`.
    fn holder(&self, i: usize, key: K) -> Option<usize> {
        let group = &self.defs[i].group;
        (0..self.defs.len())
            .find(|&j| j != i && self.defs[j].group == *group && self.keys[j] == key)
    }

    fn swap_in(&mut self, i: usize, key: K) -> Option<A> {
        let holder = self.holder(i, key);
        if let Some(j) = holder {
            self.keys[j] = self.keys[i];
        }
        self.keys[i] = key;
        holder.map(|j| self.defs[j].action)
    }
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
    }
    use Act::*;

    fn def(action: Act, name: &str, group: &str, default: char) -> ActionDef<Act, char> {
        ActionDef {
            action,
            name: name.into(),
            label: name.into(),
            group: group.into(),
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
        BindingTable::new(defs, vec!['!']).unwrap()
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
        let error = BindingTable::new(defs, vec!['!']).unwrap_err();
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
    fn loading_a_key_that_is_another_actions_default_resets_that_group() {
        let mut table = table();
        let warnings = table.load(&stored(&[("interact", 'c')]));
        assert_eq!(keys(&table), [' ', 'c', 'e', 'w']);
        assert_eq!(warnings.len(), 1);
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
