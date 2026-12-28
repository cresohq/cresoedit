/// CresoEdit patch: the inspector is gone; [`crate::Element`] still names this type.
#[derive(Debug, Eq, PartialEq, Hash, Clone)]
pub struct InspectorElementId {}

impl Into<InspectorElementId> for &InspectorElementId {
    fn into(self) -> InspectorElementId {
        self.clone()
    }
}
