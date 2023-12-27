use btleplug::platform::Peripheral; 
use btleplug::api::Peripheral as _;

pub async fn get_peripheral_name(peripheral: Peripheral) -> Option<String> {
    peripheral.properties().await.unwrap().unwrap().local_name 
}