use bakawatch_egress::proxy::upstream::authority_form;

#[test]
fn authority_form_brackets_ipv6() {
    assert_eq!(authority_form("example.com", 443), "example.com:443");
    assert_eq!(authority_form("::1", 8443), "[::1]:8443");
    assert_eq!(authority_form("[::1]", 8443), "[::1]:8443");
    assert_eq!(authority_form("93.184.216.34", 80), "93.184.216.34:80");
}
