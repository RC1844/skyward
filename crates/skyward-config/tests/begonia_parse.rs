#[test]
fn begonia_parses() {
    let text = include_str!("../../../devices/begonia.toml");
    match skyward_config::DeviceConfig::parse(text) {
        Ok(c) => println!("OK codename={}", c.device.codename),
        Err(e) => panic!("begonia.toml parse failed: {e:#}"),
    }
}
