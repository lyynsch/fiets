pub mod adapter_state;
#[cfg(target_os = "android")]
pub mod android;
pub mod device_context;
pub mod discovery;
pub mod error;
pub mod peripheral;
#[cfg(test)]
pub mod testing;
