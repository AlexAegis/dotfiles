use std::{
    collections::{BTreeMap, HashMap, HashSet},
    mem,
    time::Duration,
};

use crate::{
    session_state::{Activity, ListedSession, is_hex_id},
    session_store::SessionScan,
};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum SessionKey {
    Record(String),
    OpenCode {
        root: String,
        user: String,
        verified: bool,
    },
}

fn root_name(id: &str) -> Option<&str> {
    let (root, suffix) = id.rsplit_once('-')?;
    (!root.is_empty() && is_hex_id(suffix)).then_some(root)
}

impl SessionKey {
    fn of(record: &ListedSession) -> Self {
        let state = &record.state;
        if state.host == "opencode"
            && state.activity_id.is_some()
            && let Some(root) = root_name(&record.session)
        {
            Self::OpenCode {
                root: root.to_owned(),
                user: state.user.clone(),
                verified: state.user_is_verified,
            }
        } else {
            Self::Record(record.session.clone())
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct SessionGroups {
    membership: HashMap<String, SessionKey>,
    idle: BTreeMap<SessionKey, IdlePeriod>,
    next_period: u64,
}

#[derive(Debug, Default)]
pub(crate) struct IdlePeriod {
    contributors: HashMap<String, String>,
    since: u64,
    pending: Option<u64>,
    suspended: bool,
}

impl IdlePeriod {
    pub(crate) fn ping_key(&self) -> Option<String> {
        self.pending.map(|id| format!("session-{id}"))
    }

    pub(crate) fn note_ping(&mut self) {
        self.pending = None;
    }
}

#[derive(Default)]
struct Group {
    records: Vec<ListedSession>,
    unreadable: bool,
}

impl SessionGroups {
    pub(crate) fn refresh(&mut self, scan: SessionScan) -> Vec<ListedSession> {
        let mut groups = BTreeMap::<SessionKey, Group>::new();
        self.membership.retain(|id, _| scan.unreadable.contains(id));
        let mut unknown_roots = HashSet::new();
        for id in &scan.unreadable {
            if let Some(key) = self.membership.get(id) {
                groups.entry(key.clone()).or_default().unreadable = true;
            } else if let Some(root) = root_name(id) {
                unknown_roots.insert(root);
            }
        }
        for record in scan.listed {
            let key = SessionKey::of(&record);
            self.membership.insert(record.session.clone(), key.clone());
            groups.entry(key).or_default().records.push(record);
        }
        let mut previous = mem::take(&mut self.idle);
        let mut rows = Vec::with_capacity(groups.len());
        for (key, mut group) in groups {
            if let SessionKey::OpenCode { root, .. } = &key {
                group.unreadable |= unknown_roots.contains(root.as_str());
            }
            let (row, period) = group.resolve(
                &key,
                previous.remove(&key),
                &scan.unreadable,
                &mut self.next_period,
            );
            if let Some(mut row) = row {
                if let SessionKey::OpenCode { root, .. } = &key {
                    row.session.clone_from(root);
                }
                rows.push(row);
            }
            if let Some(period) = period {
                self.idle.insert(key, period);
            }
        }
        rows.sort_by(|a, b| a.session.cmp(&b.session));
        rows
    }

    pub(crate) fn eligible(
        &mut self,
        now: u64,
        after: Duration,
    ) -> impl Iterator<Item = &mut IdlePeriod> {
        self.idle.values_mut().filter(move |period| {
            !period.suspended && now.saturating_sub(period.since) >= after.as_secs()
        })
    }
}

impl Group {
    fn resolve(
        mut self,
        key: &SessionKey,
        before: Option<IdlePeriod>,
        unreadable: &HashSet<String>,
        next_period: &mut u64,
    ) -> (Option<ListedSession>, Option<IdlePeriod>) {
        let conflict = self
            .records
            .windows(2)
            .any(|pair| pair[0].state.folder != pair[1].state.folder);
        let winner = self.records.iter().enumerate().max_by_key(|(_, row)| {
            let priority = match row.state.activity {
                Activity::Active => 3,
                Activity::Waiting => 2,
                Activity::Idle if !conflict => 0,
                Activity::Open | Activity::Idle => 1,
            };
            (priority, row.state.sent_at, &row.session)
        });
        if let Some((index, row)) = winner
            && matches!(row.state.activity, Activity::Active | Activity::Waiting)
        {
            return (Some(self.records.swap_remove(index)), None);
        }
        let mut period = self.idle_period(before, unreadable, next_period);
        let mut row = winner
            .map(|(index, _)| index)
            .map(|index| self.records.swap_remove(index));
        if conflict && let Some(row) = &mut row {
            row.state.activity = Activity::Open;
            row.state.waits_for.clear();
        }
        if let Some(period) = &mut period {
            if let Some(row) = &mut row
                && row.state.activity == Activity::Idle
            {
                period.suspended = self.unreadable;
                match key {
                    SessionKey::Record(_) => period.since = row.state.since,
                    SessionKey::OpenCode { .. } => row.state.since = period.since,
                }
            } else {
                period.suspended = true;
            }
        }
        (row, period)
    }

    fn idle_period(
        &self,
        before: Option<IdlePeriod>,
        unreadable: &HashSet<String>,
        next_period: &mut u64,
    ) -> Option<IdlePeriod> {
        let mut period = before.unwrap_or_default();
        let mut contributors = HashMap::new();
        let mut changed = false;
        let mut latest = None;
        for record in &self.records {
            if record.state.activity != Activity::Idle {
                continue;
            }
            let state = &record.state;
            let id = state
                .activity_id
                .clone()
                .unwrap_or_else(|| state.since.to_string());
            let old = period.contributors.get(&record.session);
            if old != Some(&id) {
                changed |= old.is_some();
                latest = latest.max(Some(state.since));
            }
            contributors.insert(record.session.clone(), id);
        }
        period
            .contributors
            .retain(|id, _| unreadable.contains(id) || contributors.contains_key(id));
        if changed || period.contributors.is_empty() {
            period.since = latest?;
            period.pending = Some(*next_period);
            *next_period += 1;
        }
        period.contributors.extend(contributors);
        Some(period)
    }
}
