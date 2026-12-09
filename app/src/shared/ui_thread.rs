//! CEFのUIのスレッドで処理を動かす。
//! 画面からの依頼(app://ui/ipc/...)はIOのスレッドで届くので、窓・ビュー・ブラウザを触る処理は、ここからUIのスレッドへ回す
//! (設計書「窓の組み立て」)。

use cef::*;
use std::sync::{Arc, Mutex};

type Job = Box<dyn FnOnce() + Send>;

wrap_task! {
    struct UiTask {
        job: Arc<Mutex<Option<Job>>>,
    }

    impl Task {
        fn execute(&self) {
            let job = self.job.lock().ok().and_then(|mut job| job.take());
            if let Some(job) = job {
                job();
            }
        }
    }
}

fn task_of(job: impl FnOnce() + Send + 'static) -> Task {
    UiTask::new(Arc::new(Mutex::new(Some(Box::new(job)))))
}

/// UIのスレッドで、あとで動かす
pub fn post(job: impl FnOnce() + Send + 'static) {
    post_task(ThreadId::UI, Some(&mut task_of(job)));
}

/// UIのスレッドで、ms ミリ秒あとに動かす
pub fn post_delayed(ms: i64, job: impl FnOnce() + Send + 'static) {
    post_delayed_task(ThreadId::UI, Some(&mut task_of(job)), ms);
}

/// UIのスレッドにいれば、すぐ動かす。ほかのスレッドなら、UIのスレッドへ回す
pub fn run(job: impl FnOnce() + Send + 'static) {
    if currently_on(ThreadId::UI) != 0 {
        job();
    } else {
        post(job);
    }
}
