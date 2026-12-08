use super::*;

#[tokio::test(start_paused = true)]
async fn a_sampler_on_a_given_machine_starts_at_its_cores() {
    let sampler = Machine::of(1 << 30, 6).sampler().unwrap();
    assert_eq!(sampler.cores(), 6);
    assert_eq!(sampler.capacity().current(), 6);
    assert_eq!(places::places(3).current(), 3);
}
