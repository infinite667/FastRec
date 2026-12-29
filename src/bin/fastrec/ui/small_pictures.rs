//! Small pictures of screenshots, read when they come into view.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

use egui::{ColorImage, Context, TextureHandle, TextureOptions};

use crate::newest_first::NewestFirst;

/// Kept besides those one can see, so they are there at once when a page is
/// opened again.
const KEPT: usize = 60;
/// This many may wait to be read. Whoever scrolls on does not need the others.
const WAITING: usize = 200;

type Read = (PathBuf, Option<ColorImage>);

struct Small {
    /// `None` while it is read, or when it cannot be.
    picture: Option<TextureHandle>,
    seen: u64,
}

#[derive(Default)]
pub(crate) struct SmallPictures {
    /// Started with the first one.
    readers: Option<(NewestFirst<PathBuf>, Receiver<Read>)>,
    all: HashMap<PathBuf, Small>,
    frame: u64,
}

fn start(ctx: &Context) -> (NewestFirst<PathBuf>, Receiver<Read>) {
    let (tx, done) = channel();
    let ctx = ctx.clone();
    let read = move |path: PathBuf| {
        fastrec::win_ffi::lower_thread_priority();
        let picture = fastrec::screenshot::small::of(&path);
        let picture = picture.map(|p| ColorImage::from_rgba_unmultiplied([p.width() as usize, p.height() as usize], p.as_raw()));
        if tx.send((path, picture)).is_ok() {
            ctx.request_repaint();
        }
    };
    (NewestFirst::start(2, WAITING, read), done)
}

impl SmallPictures {
    /// Before the first one of a frame is asked for: takes in what was read,
    /// and lets go of those that were not seen for longest.
    pub(crate) fn begin_frame(&mut self, ctx: &Context) {
        self.tidy();
        self.frame += 1;
        let Some((readers, done)) = &self.readers else { return };
        readers.begin_group();
        for (path, picture) in done.try_iter() {
            if let Some(small) = self.all.get_mut(&path) {
                small.picture = picture.map(|p| ctx.load_texture("screenshot", p, TextureOptions::LINEAR));
            }
        }
    }

    pub(crate) fn get(&mut self, ctx: &Context, path: &Path) -> Option<TextureHandle> {
        if let Some(small) = self.all.get_mut(path) {
            small.seen = self.frame;
            return small.picture.clone();
        }
        self.all.insert(path.to_owned(), Small { picture: None, seen: self.frame });
        let (readers, _) = self.readers.get_or_insert_with(|| start(ctx));
        if let Some(passed) = readers.add(path.to_owned()) {
            // Asked for again when it comes back into view.
            self.all.remove(&passed);
        }
        None
    }

    /// Only if it is there already.
    pub(crate) fn known(&self, path: &Path) -> Option<TextureHandle> {
        self.all.get(path)?.picture.clone()
    }

    /// The file is another one now, or gone.
    pub(crate) fn forget(&mut self, path: &Path) {
        self.all.remove(path);
    }

    /// The file has another name.
    pub(crate) fn moved(&mut self, from: &Path, to: &Path) {
        if let Some(small) = self.all.remove(from) {
            self.all.insert(to.to_owned(), small);
        }
    }

    pub(crate) fn tidy(&mut self) {
        let mut ages: Vec<u64> = self.all.values().map(|s| s.seen).filter(|seen| *seen != self.frame).collect();
        if ages.len() > KEPT {
            ages.sort_unstable();
            let limit = ages[ages.len() - KEPT];
            self.all.retain(|_, s| s.seen >= limit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_out_of_sight_are_let_go() {
        let (ctx, mut pictures) = (Context::default(), SmallPictures::default());
        let name = |n: usize| PathBuf::from(format!("no such picture {n}.png"));
        for n in 0..WAITING * 2 {
            pictures.begin_frame(&ctx);
            assert!(pictures.get(&ctx, &name(n)).is_none());
        }
        assert!(pictures.all.len() <= KEPT + 2);
        assert!(pictures.all.contains_key(&name(WAITING * 2 - 1)) && !pictures.all.contains_key(&name(0)));
        // All that one can see stay, however many. New names: the ones above may
        // still wait to be read, and are passed over then.
        let name = |n: usize| name(1000 + n);
        pictures.begin_frame(&ctx);
        (0..KEPT * 2).for_each(|n| drop(pictures.get(&ctx, &name(n))));
        pictures.tidy();
        assert!((0..KEPT * 2).all(|n| pictures.all.contains_key(&name(n))));
        pictures.moved(&name(0), Path::new("another name"));
        assert!(!pictures.all.contains_key(&name(0)) && pictures.known(Path::new("another name")).is_none());
        pictures.forget(Path::new("another name"));
        assert!(!pictures.all.contains_key(Path::new("another name")));
    }
}
