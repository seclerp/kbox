use gpui_kit::{Context, Task};
use kbox_daemon_client::service::{DaemonService, DaemonStatus};

pub struct DaemonModel {
    status: DaemonStatus,
    service: DaemonService,
    _watch: Task<()>,
}

impl DaemonModel {
    pub fn new(service: DaemonService, cx: &mut Context<Self>) -> Self {
        let status = service.status();
        let mut service_watch = service.clone();
        let watch = cx.spawn(async move |entity, cx| {
            while let Some(status) = service_watch.changed().await {
                if entity
                    .update(cx, |model, cx| {
                        model.status = status;
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });

        Self {
            status,
            service,
            _watch: watch,
        }
    }

    pub fn status(&self) -> &DaemonStatus {
        &self.status
    }

    pub fn service(&self) -> &DaemonService {
        &self.service
    }
}
