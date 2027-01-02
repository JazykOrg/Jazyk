// The read indices of one derivation. Mirrors docs/compiler/graph.md#derived-data.
use super::*;

// The read indices of one derivation (docs/compiler/graph.md#derived-data). While a
// `ReadScope` borrows a store, nothing can change the store, so the whole-graph scans
// that a board derivation repeats per goal (`requirements_referencing`,
// `derive::instance_types`, `board::level_members`) answer from indices built on
// first use and dropped with the scope. Each index holds what the scan it replaces
// computes.
pub struct ReadScope<'a> {
    prev: Option<std::rc::Rc<ScopeIndex>>,
    _store: std::marker::PhantomData<&'a Store>,
}

#[derive(Default)]
pub(crate) struct ScopeIndex {
    store: usize,
    requirements_of: std::cell::OnceCell<BTreeMap<String, Vec<String>>>,
    instance_types: std::cell::OnceCell<BTreeMap<String, String>>,
    children: std::cell::OnceCell<BTreeMap<String, Vec<String>>>,
    scope_roots: std::cell::OnceCell<BTreeMap<String, Vec<String>>>,
    findings: std::cell::OnceCell<std::collections::HashMap<String, BTreeSet<String>>>,
    spoken: std::cell::OnceCell<std::rc::Rc<crate::goals::SpokenText>>,
    statement_hashes: std::cell::OnceCell<std::collections::HashMap<String, String>>,
    unread_parts: std::cell::RefCell<BTreeMap<String, std::rc::Rc<crate::goals::UnreadPart>>>,
    ledger_causes: std::cell::OnceCell<std::collections::HashMap<String, Cause>>,
    settled: std::cell::OnceCell<std::rc::Rc<crate::trace::Settled>>,
    indices: std::cell::OnceCell<std::rc::Rc<crate::derive::Indices>>,
}

thread_local! {
    static READ_SCOPE: std::cell::RefCell<Option<std::rc::Rc<ScopeIndex>>> =
        const { std::cell::RefCell::new(None) };
}

impl<'a> ReadScope<'a> {
    pub fn enter(store: &'a Store) -> ReadScope<'a> {
        let index = std::rc::Rc::new(ScopeIndex {
            store: store as *const Store as usize,
            ..Default::default()
        });
        let prev = READ_SCOPE.with(|s| s.borrow_mut().replace(index));
        ReadScope {
            prev,
            _store: std::marker::PhantomData,
        }
    }
}

impl<'a> ReadScope<'a> {
    // The scope open over this store already, or one of its own for a pass that asks the
    // same question about many nodes.
    pub(crate) fn within(store: &'a Store) -> Option<ReadScope<'a>> {
        ScopeIndex::of(store)
            .is_none()
            .then(|| ReadScope::enter(store))
    }
}

impl Drop for ReadScope<'_> {
    fn drop(&mut self) {
        let prev = self.prev.take();
        READ_SCOPE.with(|s| *s.borrow_mut() = prev);
    }
}

impl ScopeIndex {
    // The index of the scope open over this very store, if one is.
    pub(crate) fn of(store: &Store) -> Option<std::rc::Rc<ScopeIndex>> {
        READ_SCOPE.with(|s| {
            s.borrow()
                .as_ref()
                .filter(|ix| ix.store == store as *const Store as usize)
                .cloned()
        })
    }

    // The indices of `derive`. The link levels in them read every document.
    pub(crate) fn indices(&self, store: &Store) -> std::rc::Rc<crate::derive::Indices> {
        let build = || std::rc::Rc::new(crate::derive::Indices::build(store));
        self.indices.get_or_init(build).clone()
    }

    // Entity id (redirects followed) to the requirements naming it, by id.
    pub(crate) fn requirements_of(&self, store: &Store) -> &BTreeMap<String, Vec<String>> {
        self.requirements_of.get_or_init(|| {
            let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for (rid, r) in &store.graph.requirements {
                for e in &r.entities {
                    let list = out.entry(store.resolve_id(e).to_string()).or_default();
                    if list.last() != Some(rid) {
                        list.push(rid.clone());
                    }
                }
            }
            out
        })
    }

    pub(crate) fn instance_types(
        &self,
        compute: impl FnOnce() -> BTreeMap<String, String>,
    ) -> &BTreeMap<String, String> {
        self.instance_types.get_or_init(compute)
    }

    // The requirements a link settles (docs/compiler/trace.md#what-a-link-settles).
    pub(crate) fn settled(
        &self,
        compute: impl FnOnce() -> crate::trace::Settled,
    ) -> std::rc::Rc<crate::trace::Settled> {
        self.settled
            .get_or_init(|| std::rc::Rc::new(compute()))
            .clone()
    }

    // Node id to the open diagnostics a session may settle that name it.
    pub(crate) fn open_findings(
        &self,
        store: &Store,
    ) -> &std::collections::HashMap<String, BTreeSet<String>> {
        self.findings.get_or_init(|| {
            let mut out = std::collections::HashMap::<String, BTreeSet<String>>::new();
            for (id, d) in &store.graph.diagnostics {
                if d.lifecycle == "open" && !crate::tools::harness_owned_rule(&d.rule) {
                    for subject in &d.subjects {
                        out.entry(subject.clone()).or_default().insert(id.clone());
                    }
                }
            }
            out
        })
    }

    // What the statements and their quotes say, for a look for names in them.
    pub(crate) fn spoken(&self, store: &Store) -> std::rc::Rc<crate::goals::SpokenText> {
        let read = || std::rc::Rc::new(crate::goals::SpokenText::of(store));
        self.spoken.get_or_init(read).clone()
    }

    // Requirement id to the hash of its statement.
    pub(crate) fn statement_hashes(
        &self,
        store: &Store,
    ) -> &std::collections::HashMap<String, String> {
        self.statement_hashes.get_or_init(|| {
            let requirements = store.graph.requirements.iter();
            requirements
                .map(|(id, r)| (id.clone(), super::v5::statement_hash(&r.statement)))
                .collect()
        })
    }

    // The unread statements that the next review of an entity shows.
    pub(crate) fn unread_part(
        &self,
        entity: &str,
        compute: impl FnOnce() -> crate::goals::UnreadPart,
    ) -> std::rc::Rc<crate::goals::UnreadPart> {
        if let Some(known) = self.unread_parts.borrow().get(entity) {
            return known.clone();
        }
        let part = std::rc::Rc::new(compute());
        let mut parts = self.unread_parts.borrow_mut();
        parts.insert(entity.to_string(), part.clone());
        part
    }

    // Subject to the record that explains a ledger goal on it.
    pub(crate) fn ledger_causes(&self, store: &Store) -> &std::collections::HashMap<String, Cause> {
        self.ledger_causes
            .get_or_init(|| crate::goals::ledger_causes(store))
    }

    // Parent id to its direct children, by id.
    pub(crate) fn children(&self, store: &Store) -> &BTreeMap<String, Vec<String>> {
        self.children.get_or_init(|| {
            let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for (id, e) in &store.graph.entities {
                if let Some(p) = &e.parent {
                    out.entry(p.clone()).or_default().push(id.clone());
                }
            }
            out
        })
    }

    // Scope to its parentless entities, by id.
    pub(crate) fn scope_roots(&self, store: &Store) -> &BTreeMap<String, Vec<String>> {
        self.scope_roots.get_or_init(|| {
            let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for (id, e) in &store.graph.entities {
                if e.parent.is_none() {
                    out.entry(e.scope.clone()).or_default().push(id.clone());
                }
            }
            out
        })
    }
}
