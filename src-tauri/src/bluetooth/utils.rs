use btleplug::api::Peripheral as _;
use btleplug::platform::Peripheral;

pub async fn get_peripheral_name(peripheral: &Peripheral) -> Option<String> {
    peripheral.properties().await.unwrap().unwrap().local_name
}
