use crate::ui::decode_panel::{DecodeMessage, DecodePanel};
use crate::ui::encode_panel::{EncodeMessage, EncodePanel};
use iced::widget::{button, column, container, horizontal_rule, row, text};
use iced::{Element, Length, Subscription, Task};
use std::future::Future;
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub enum Tab {
    Encode,
    Decode,
}

#[derive(Debug, Clone)]
pub enum Message {
    TabSelected(Tab),
    Encode(crate::ui::encode_panel::EncodeMessage),
    Decode(crate::ui::decode_panel::DecodeMessage),
    FileDropped(Vec<std::path::PathBuf>),
    KeyRight,
    KeyLeft,
    KeySpace,
    /// ファイル選択ダイアログが閉じた (中身は選択結果を反映するメッセージ)
    DialogClosed(Vec<Message>),
}

pub struct App {
    pub current_tab: Tab,
    pub encode_panel: EncodePanel,
    pub decode_panel: DecodePanel,
    /// ダイアログを二重に開かないためのフラグ
    dialog_open: bool,
}

impl Default for App {
    fn default() -> Self {
        Self {
            current_tab: Tab::Encode,
            encode_panel: EncodePanel::default(),
            decode_panel: DecodePanel::default(),
            dialog_open: false,
        }
    }
}

impl App {
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            // 同期版のダイアログは画面のスレッドを止めるため、
            // フォルダによっては固まる。非同期版を Task で待つ
            Message::Encode(EncodeMessage::FilePickRequested) => {
                if !self.dialog_open {
                    let dialog = rfd::AsyncFileDialog::new().pick_file();
                    return self.wait_dialog(async move {
                        dialog
                            .await
                            .map(|f| {
                                Message::Encode(EncodeMessage::FileDropped(
                                    path_string(f.path()),
                                ))
                            })
                            .into_iter()
                            .collect()
                    });
                }
            }
            Message::Decode(DecodeMessage::FilePickRequested) => {
                if !self.dialog_open {
                    let dialog = rfd::AsyncFileDialog::new().pick_files();
                    return self.wait_dialog(async move {
                        dialog
                            .await
                            .unwrap_or_default()
                            .iter()
                            .map(|f| {
                                Message::Decode(DecodeMessage::FileDropped(
                                    path_string(f.path()),
                                ))
                            })
                            .collect()
                    });
                }
            }
            Message::Decode(DecodeMessage::CustomDirPickRequested) => {
                if !self.dialog_open {
                    let dialog = rfd::AsyncFileDialog::new().pick_folder();
                    return self.wait_dialog(async move {
                        dialog
                            .await
                            .map(|f| {
                                Message::Decode(
                                    DecodeMessage::CustomDirChanged(
                                        path_string(f.path()),
                                    ),
                                )
                            })
                            .into_iter()
                            .collect()
                    });
                }
            }
            Message::DialogClosed(results) => {
                self.dialog_open = false;
                for result in results {
                    // 反映するだけで、新しい Task は発生しない
                    let _ = self.update(result);
                }
            }
            Message::TabSelected(tab) => {
                self.current_tab = tab;
            }
            Message::Encode(msg) => {
                self.encode_panel.update(msg);
            }
            Message::Decode(msg) => {
                self.decode_panel.update(msg);
            }
            Message::FileDropped(paths) => {
                for path in paths {
                    let s = path.to_string_lossy().to_string();
                    match self.current_tab {
                        Tab::Encode => {
                            self.encode_panel.update(
                                crate::ui::encode_panel::EncodeMessage::FileDropped(s),
                            );
                        }
                        Tab::Decode => {
                            self.decode_panel.update(
                                crate::ui::decode_panel::DecodeMessage::FileDropped(s),
                            );
                        }
                    }
                }
            }
            // キー操作はQRウィンドウ表示中のみ有効
            Message::KeyRight | Message::KeySpace => {
                if self.encode_panel.qr_window.is_some() {
                    self.encode_panel.update(
                        crate::ui::encode_panel::EncodeMessage::QrWindow(
                            crate::ui::qr_window::QrWindowMessage::NextPage,
                        ),
                    );
                }
            }
            Message::KeyLeft => {
                if self.encode_panel.qr_window.is_some() {
                    self.encode_panel.update(
                        crate::ui::encode_panel::EncodeMessage::QrWindow(
                            crate::ui::qr_window::QrWindowMessage::PrevPage,
                        ),
                    );
                }
            }
        }
        Task::none()
    }

    fn wait_dialog(
        &mut self,
        dialog: impl Future<Output = Vec<Message>> + Send + 'static,
    ) -> Task<Message> {
        self.dialog_open = true;
        Task::perform(dialog, Message::DialogClosed)
    }

    pub fn subscription(&self) -> Subscription<Message> {
        iced::event::listen_with(|event, _status, _id| match event {
            iced::Event::Window(iced::window::Event::FileDropped(path)) => {
                Some(Message::FileDropped(vec![path]))
            }
            iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                key,
                ..
            }) => match key {
                iced::keyboard::Key::Named(
                    iced::keyboard::key::Named::ArrowRight,
                ) => Some(Message::KeyRight),
                iced::keyboard::Key::Named(
                    iced::keyboard::key::Named::ArrowLeft,
                ) => Some(Message::KeyLeft),
                iced::keyboard::Key::Named(
                    iced::keyboard::key::Named::Space,
                ) => Some(Message::KeySpace),
                _ => None,
            },
            _ => None,
        })
    }

    pub fn view(&self) -> Element<'_, Message> {
        // QRコード表示中は画面全体をQRビューアに明け渡す
        if let Some(ref w) = self.encode_panel.qr_window {
            return container(
                w.view()
                    .map(crate::ui::encode_panel::EncodeMessage::QrWindow)
                    .map(Message::Encode),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
        }

        // 通常表示: タブバー + コンテンツ
        let tab_bar = row![
            tab_button("QRコード生成", Tab::Encode, &self.current_tab),
            tab_button("データ復元", Tab::Decode, &self.current_tab),
        ]
        .spacing(4)
        .padding(8);

        let content: Element<Message> = match self.current_tab {
            Tab::Encode => self.encode_panel.view().map(Message::Encode),
            Tab::Decode => self.decode_panel.view().map(Message::Decode),
        };

        let body = column![
            tab_bar,
            horizontal_rule(1),
            container(content)
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(12),
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        container(body).width(Length::Fill).height(Length::Fill).into()
    }
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().to_string()
}

fn tab_button<'a>(
    label: &'a str,
    tab: Tab,
    current: &Tab,
) -> Element<'a, Message> {
    let is_active = &tab == current;
    let btn = button(text(label).size(14));
    if is_active {
        btn.style(button::primary)
    } else {
        btn.style(button::secondary)
    }
    .on_press(Message::TabSelected(tab))
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_result_is_applied() {
        let mut app = App { dialog_open: true, ..App::default() };
        let picked = Message::Encode(EncodeMessage::FileDropped("a".into()));
        let _ = app.update(Message::DialogClosed(vec![picked]));
        assert_eq!(app.encode_panel.file_path, "a");
        assert!(!app.dialog_open);
    }
}
