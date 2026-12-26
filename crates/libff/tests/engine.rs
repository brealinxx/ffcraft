use libff::{Capability, CapabilityRegistry, Edition};
#[cfg(not(feature = "native-ffmpeg"))]
use libff::{Engine, ErrorKind, TaskState};

#[test]
fn capability_registry_separates_free_and_pro_features() {
    let free = CapabilityRegistry::for_edition(Edition::Free);
    let pro = CapabilityRegistry::for_edition(Edition::Pro);

    assert!(free.allows(Capability::BasicTranscode));
    assert!(!free.allows(Capability::ProfessionalInspector));
    assert!(pro.allows(Capability::ProfessionalInspector));
}

#[cfg(not(feature = "native-ffmpeg"))]
#[test]
fn unavailable_backend_keeps_task_lifecycle_observable() {
    let engine = Engine::new(Default::default()).expect("engine should initialize");
    let task = engine
        .probe("missing-media-file.mp4")
        .expect("task should be accepted");
    let task_id = task.id();
    let error = task.wait().expect_err("backend should be unavailable");

    assert_eq!(error.kind, ErrorKind::RuntimeUnavailable);
    assert_eq!(
        engine.task(task_id).expect("task snapshot").state,
        TaskState::Failed
    );
}
