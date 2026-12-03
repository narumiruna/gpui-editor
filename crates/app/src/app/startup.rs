use std::{
    fs, io,
    path::{Path, PathBuf},
};

use gpui::{Context, Window};

use super::{
    DocumentFile, DocumentTab, Shell, Workspace, session,
    sidebar::{Snapshot, snapshot},
};

#[derive(Debug)]
pub(super) struct InitialWorkspace {
    pub(super) workspace: Workspace,
    pub(super) tree: Snapshot,
    pub(super) documents: Vec<DocumentFile>,
    pub(super) selected: Option<usize>,
    pub(super) warning: Option<String>,
}

impl InitialWorkspace {
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        let path = path.canonicalize()?;
        let metadata = fs::symlink_metadata(&path)?;
        let root = if metadata.is_dir() {
            &path
        } else if metadata.is_file() {
            path.parent()
                .ok_or_else(|| io::Error::other("the file has no parent folder"))?
        } else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a regular file or folder",
            ));
        };
        let workspace = Workspace::open(root)?;
        if workspace.root() != root {
            return Err(io::Error::other("the requested folder changed"));
        }
        let document = if metadata.is_file() {
            let document = workspace.read_document(&path)?;
            if document.path() != path {
                return Err(io::Error::other("the requested file changed"));
            }
            Some(document)
        } else {
            None
        };
        let (tree, warning) = match snapshot(&workspace, Vec::new()) {
            Ok(tree) => (tree, None),
            Err(error) if document.is_some() && error.kind() == io::ErrorKind::PermissionDenied => {
                workspace.check_root()?;
                let warning = format!(
                    "Could not list folder {}: {error}",
                    workspace.root().display()
                );
                (Snapshot::new(), Some(warning))
            }
            Err(error) => return Err(error),
        };
        Ok(Self {
            tree,
            workspace,
            selected: document.as_ref().map(|_| 0),
            documents: document.into_iter().collect(),
            warning,
        })
    }
}

impl Shell {
    pub(super) fn start_session(
        &mut self,
        initial: Option<InitialWorkspace>,
        session_path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(initial) = initial {
            self.session_path = session_path;
            self.show_initial_workspace(initial, window, cx);
            if let Some(path) = self
                .current()
                .and_then(DocumentTab::path)
                .map(Path::to_owned)
            {
                self.sidebar.record_open(&path);
            }
            cx.notify();
        } else if let Some(path) = session_path {
            self.restore_session(path, window, cx);
        }
    }

    pub(super) fn restore_session(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session_path = Some(path.clone());
        self.restoring = true;
        cx.spawn_in(window, async move |shell, cx| {
            let restored = cx.background_executor().spawn(async move { session::restore(&path) }).await;
            let _ = shell.update_in(cx, |shell, window, cx| {
                if !std::mem::take(&mut shell.restoring) {
                    return;
                }
                match restored {
                    Ok(Some(restored)) => shell.show_initial_workspace(restored, window, cx),
                    Ok(None) => {}
                    Err(error) => {
                        shell.error = Some(format!(
                            "Could not restore the last workspace: {error}. Choose a folder to continue."
                        ));
                    }
                }
                cx.notify();
            });
        }).detach();
    }

    fn show_initial_workspace(
        &mut self,
        initial: InitialWorkspace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sidebar
            .reset(initial.workspace.root(), initial.tree, window, cx);
        self.workspace = Some(initial.workspace);
        self.error = initial.warning;
        let mut selected = None;
        for (index, file) in initial.documents.into_iter().enumerate() {
            let id = self.add_tab(Some(file), window, cx);
            if initial.selected == Some(index) {
                selected = Some(id);
            }
        }
        if let Some(id) = selected.or_else(|| self.tabs.first().map(|tab| tab.id)) {
            self.select_tab(id, window, cx);
        }
    }
}

#[cfg(test)]
mod tests;
