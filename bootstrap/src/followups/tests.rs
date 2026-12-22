use super::*;

#[test]
fn severities_order_errors_first() {
    assert!(Severity::Error < Severity::Warning && Severity::Warning < Severity::Info);
    for s in Severity::ALL {
        assert_eq!(Severity::parse(s.name()), Some(s));
    }
    assert_eq!(Severity::parse("fatal"), None);
}
