use lumen_collector::system::SystemCollector;

#[test]
fn gpu_lookup_matches_the_process_sample_before_truncation() {
    let mut collector = SystemCollector::new(None);
    let sample = collector.collect();
    assert!(sample.pid_info.len() >= sample.processes.len());
    for p in &sample.processes {
        let (name, elapsed) = &sample.pid_info[&p.pid];
        assert_eq!(name, &p.name);
        assert_eq!(*elapsed, p.elapsed_s);
    }
    let pid = std::process::id();
    let (_, elapsed) = &sample.pid_info[&pid];
    assert!(elapsed.is_some_and(|secs| secs <= sample.uptime_s + 1));
}
