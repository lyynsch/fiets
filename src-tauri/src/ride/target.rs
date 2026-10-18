/**
 * What the trainer should do: hold a power (ERG), or let the rider ride freely (see D2 in
 * BACKEND_PLAN.md for how "free" is applied).
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /** W */
    Power(u16),
    Free,
}
