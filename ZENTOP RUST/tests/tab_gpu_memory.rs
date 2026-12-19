use gtk::prelude::*;
use std::rc::Rc;
use zentop::{
    gpu_memory::{Activity, GpuDeviceMemory, GpuMemoryUsage, ProcessGpuMemory},
    tab_gpu_memory::GpuMemoryPage,
    util::AppContext,
};

#[test]
#[ignore = "requires an X11 or Wayland display"]
fn gpu_memory_keeps_capacity_and_observed_client_memory_distinct() {
    gtk::disable_setlocale();
    gtk::init().unwrap();
    let window = gtk::OffscreenWindow::new();
    let page = GpuMemoryPage::new(Rc::new(AppContext::new(&window)));
    window.add(page.widget());
    window.show_all();
    let discrete = GpuDeviceMemory {
        id: "0000:01:00.0".into(),
        activity: Activity::Busy(48),
        name: "Discrete fixture".into(),
        driver: "amdgpu".into(),
        vram: Some(GpuMemoryUsage {
            used: 3 * 1024_u64.pow(3),
            total: 8 * 1024_u64.pow(3),
            free: 5 * 1024_u64.pow(3),
            reserved: None,
        }),
        shared: None,
        observed: ProcessGpuMemory::default(),
    };
    let integrated = GpuDeviceMemory {
        id: "0000:00:02.0".into(),
        activity: Activity::Engines(vec![("render".into(), 21)]),
        name: "Integrated fixture".into(),
        driver: "i915".into(),
        vram: None,
        shared: None,
        observed: ProcessGpuMemory {
            shared: Some(256 * 1024 * 1024),
            vram: None,
        },
    };
    page.apply(&[discrete.clone(), integrated.clone()]);
    let labels = visible_text(page.widget());
    assert!(
        labels
            .iter()
            .any(|label| label.contains("GPU busy") && label.contains("48%"))
    );
    assert!(labels.iter().any(|label| label.contains("render 21%")));
    assert!(labels.iter().any(|label| label == "Discrete fixture"));
    assert!(
        labels
            .iter()
            .any(|label| label.contains("3.0GB / 8.0GB") && label.contains("38%"))
    );
    assert!(labels.iter().any(|label| label.contains("Free 5.0GB")));
    assert!(labels.iter().any(|label| label == "256.0MB"));
    assert!(labels.iter().any(|label| label.contains("visible clients")));

    page.apply(&[integrated.clone(), discrete.clone()]);
    let names: Vec<_> = visible_text(page.widget())
        .into_iter()
        .filter(|s| s.ends_with(" fixture"))
        .collect();
    assert_eq!(names, ["Integrated fixture", "Discrete fixture"]);
    let mut integrated = integrated;
    integrated.observed.shared = Some(128 * 1024 * 1024);
    page.apply(&[integrated]);
    let labels = visible_text(page.widget());
    assert!(labels.iter().all(|label| label != "Discrete fixture"));
    assert!(labels.iter().any(|label| label == "128.0MB"));
    assert!(labels.iter().any(|label| label.contains("Peak 256.0MB")));
    page.apply(&[]);
    assert_eq!(
        visible_text(page.widget()),
        ["No GPU memory readings are available."]
    );

    // SAFETY: the window and its children are never used after this.
    unsafe { window.destroy() };
}

fn visible_text(widget: &impl IsA<gtk::Widget>) -> Vec<String> {
    let widget = widget.as_ref();
    if !widget.is_visible() {
        return Vec::new();
    }
    if let Some(label) = widget.downcast_ref::<gtk::Label>() {
        return vec![label.label().into()];
    }
    widget
        .downcast_ref::<gtk::Container>()
        .map_or_else(Vec::new, |container| {
            container.children().iter().flat_map(visible_text).collect()
        })
}
