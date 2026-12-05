//! The Playwright tests' backend (`fiets_lib::e2e`): `fiets-e2e <port> <database file>`.
//! Built only with the `e2e` feature; `e2e/support/backend.ts` starts one for each test.

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let mut args = std::env::args().skip(1);
    let port = args.next().and_then(|port| port.parse::<u16>().ok());
    let (Some(port), Some(database)) = (port, args.next()) else {
        log::error!("Usage: fiets-e2e <port> <database file>");
        std::process::exit(2);
    };
    if let Err(e) = fiets_lib::e2e::serve(port, database.into()) {
        log::error!("{e}");
        std::process::exit(1);
    }
}
