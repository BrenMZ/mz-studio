//! Local project-scoped collaboration contract. No provider call or live storage.
use serde_json::Value;
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScopeError {
    InvalidScope,
    InvalidMessage,
    StaleRevision,
    Capacity,
    Duplicate,
    NotFound,
}
fn valid_id(s: &str) -> bool {
    matches!(s, "general" | "main")
        || (s.len() == 32
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}
/// Scope is derived from trusted current server state, not client-supplied membership.
pub fn scope<'a>(state: &'a Value, project: &str, thread: &str) -> Result<&'a Value, ScopeError> {
    if !valid_id(project) || !valid_id(thread) {
        return Err(ScopeError::InvalidScope);
    }
    let projects = state["projects"]
        .as_array()
        .ok_or(ScopeError::InvalidScope)?;
    if !projects.iter().any(|p| p["id"].as_str() == Some(project)) {
        return Err(ScopeError::InvalidScope);
    }
    state["threads"]
        .as_array()
        .ok_or(ScopeError::InvalidScope)?
        .iter()
        .find(|t| t["id"].as_str() == Some(thread) && t["project_id"].as_str() == Some(project))
        .ok_or(ScopeError::InvalidScope)
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handoff {
    pub id: String,
    pub sender: String,
    pub recipient: String,
    pub text: String,
    pub sequence: u64,
    pub acknowledged: bool,
}
#[derive(Debug, Default, Clone)]
pub struct Inbox {
    project: String,
    revision: u64,
    events: Vec<Handoff>,
}
impl Inbox {
    pub fn new(project: &str) -> Result<Self, ScopeError> {
        if !valid_id(project) {
            return Err(ScopeError::InvalidScope);
        }
        Ok(Self {
            project: project.into(),
            ..Self::default()
        })
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    /// Membership and revision are checked for each write. The caller must authenticate actors separately.
    pub fn enqueue(
        &mut self,
        state: &Value,
        expected: u64,
        mut handoff: Handoff,
    ) -> Result<u64, ScopeError> {
        scope(state, &self.project, &handoff.sender)?;
        scope(state, &self.project, &handoff.recipient)?;
        if handoff.sender == handoff.recipient
            || !valid_id(&handoff.id)
            || handoff.id.len() != 32
            || handoff.text.trim().is_empty()
            || handoff.text.chars().count() > 1000
            || handoff
                .text
                .chars()
                .any(|c| c < ' ' && !matches!(c, '\t' | '\n' | '\r'))
            || handoff.sequence != 0
            || handoff.acknowledged
        {
            return Err(ScopeError::InvalidMessage);
        }
        if self.revision != expected {
            return Err(ScopeError::StaleRevision);
        }
        if self.events.iter().any(|e| e.id == handoff.id) {
            return Err(ScopeError::Duplicate);
        }
        if self.events.len() >= 256 {
            return Err(ScopeError::Capacity);
        }
        self.revision = self.revision.checked_add(1).ok_or(ScopeError::Capacity)?;
        handoff.sequence = self.revision;
        self.events.push(handoff);
        Ok(self.revision)
    }
    /// Returns only addressed messages, never another project's or session's chat.
    pub fn pending<'a>(
        &'a self,
        state: &Value,
        recipient: &str,
    ) -> Result<Vec<&'a Handoff>, ScopeError> {
        scope(state, &self.project, recipient)?;
        Ok(self
            .events
            .iter()
            .filter(|e| {
                e.recipient == recipient
                    && !e.acknowledged
                    && scope(state, &self.project, &e.sender).is_ok()
            })
            .collect())
    }
    pub fn acknowledge(
        &mut self,
        state: &Value,
        recipient: &str,
        id: &str,
        expected: u64,
    ) -> Result<u64, ScopeError> {
        scope(state, &self.project, recipient)?;
        if expected != self.revision {
            return Err(ScopeError::StaleRevision);
        }
        let e = self
            .events
            .iter_mut()
            .find(|e| e.recipient == recipient && e.id == id)
            .ok_or(ScopeError::NotFound)?;
        if e.acknowledged {
            return Ok(self.revision);
        }
        self.revision = self.revision.checked_add(1).ok_or(ScopeError::Capacity)?;
        e.acknowledged = true;
        Ok(self.revision)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const P: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const Q: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const A: &str = "cccccccccccccccccccccccccccccccc";
    const B: &str = "dddddddddddddddddddddddddddddddd";
    const C: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
    const ID: &str = "11111111111111111111111111111111";
    fn state() -> Value {
        json!({"projects":[{"id":P},{"id":Q}],"threads":[{"id":A,"project_id":P},{"id":B,"project_id":P},{"id":C,"project_id":Q}]})
    }
    fn handoff(sender: &str, recipient: &str) -> Handoff {
        Handoff {
            id: ID.into(),
            sender: sender.into(),
            recipient: recipient.into(),
            text: "Verified render available".into(),
            sequence: 0,
            acknowledged: false,
        }
    }
    #[test]
    fn same_project_delivery_and_ack() {
        let s = state();
        let mut box_ = Inbox::new(P).unwrap();
        assert_eq!(box_.enqueue(&s, 0, handoff(A, B)), Ok(1));
        assert!(box_.pending(&s, A).unwrap().is_empty());
        assert_eq!(box_.pending(&s, B).unwrap()[0].sequence, 1);
        assert_eq!(box_.acknowledge(&s, A, ID, 1), Err(ScopeError::NotFound));
        assert_eq!(box_.acknowledge(&s, B, ID, 1), Ok(2));
        assert!(box_.pending(&s, B).unwrap().is_empty());
    }
    #[test]
    fn isolation_stale_duplicates_and_removed_sessions() {
        let mut s = state();
        let mut box_ = Inbox::new(P).unwrap();
        assert_eq!(
            box_.enqueue(&s, 0, handoff(A, C)),
            Err(ScopeError::InvalidScope)
        );
        assert_eq!(
            box_.enqueue(&s, 0, handoff(C, B)),
            Err(ScopeError::InvalidScope)
        );
        assert_eq!(box_.enqueue(&s, 0, handoff(A, B)), Ok(1));
        assert_eq!(
            box_.enqueue(&s, 0, handoff(A, B)),
            Err(ScopeError::StaleRevision)
        );
        assert_eq!(
            box_.enqueue(&s, 1, handoff(A, B)),
            Err(ScopeError::Duplicate)
        );
        assert!(box_.pending(&s, C).is_err());
        s["threads"]
            .as_array_mut()
            .unwrap()
            .retain(|t| t["id"] != A);
        assert!(box_.pending(&s, B).unwrap().is_empty());
        assert_eq!(box_.revision(), 1);
    }
}
