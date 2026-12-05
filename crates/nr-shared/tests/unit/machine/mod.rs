use super::*;

#[test]
fn the_machine_is_read() {
    let machine = Machine::read().unwrap();
    assert!(machine.memory() > 0 && machine.cores() > 0);
    assert_ne!(machine.source(), Source::Given);
}

#[test]
fn a_share_is_of_the_memory() {
    let machine = Machine::of(16 << 30, 8);
    assert_eq!(machine.share(0.125), 2 << 30);
    assert_eq!(machine.share(2.0), 16 << 30, "never more than it has");
    assert_eq!(machine.share(-1.0), 0);
    assert_eq!(machine.to_string(), "16.0 GiB (given), 8 cores");
    assert_eq!(Machine::of(1 << 30, 0).cores(), 1, "at least one core");
}

#[tokio::test(start_paused = true)]
async fn a_sampler_on_a_given_machine_starts_at_its_cores() {
    let sampler = Machine::of(1 << 30, 6).sampler().unwrap();
    assert_eq!(sampler.cores(), 6);
    assert_eq!(sampler.capacity().current(), 6);
    assert_eq!(places::places(3).current(), 3);
}

#[test]
fn bytes_read_as_a_person_reads_them() {
    assert_eq!(Bytes(512).to_string(), "512 B");
    assert_eq!(Bytes(1536).to_string(), "1.5 KiB");
    assert_eq!(Bytes(3 << 30).to_string(), "3.0 GiB");
}
