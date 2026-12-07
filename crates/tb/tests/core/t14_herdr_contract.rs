use tb::herdr::{CliHerdr, Herdr};

#[test]
#[ignore = "needs the real herdr; run by hand: cargo test -p tb --test core -- --ignored"]
fn r1_real_herdr_agent_list_parses() {
    let agents = CliHerdr::new().agent_list().unwrap();
    for agent in agents {
        assert!(!agent.name.is_empty());
    }
}
