//! Search on the settings page: a fixed index of cards and the settings
//! inside them, with words people may type for them.

use slint::ComponentHandle;

use super::vec_model;
use crate::shell::{AppWindow, Settings, SettingsHit};

/// (category, card, setting, extra words)
const INDEX: &[(i32, &str, &str, &str)] = &[
    (0, "Оформление", "Тема", "светлая тёмная цвет dark light системная"),
    (0, "Оформление", "Масштаб", "размер шрифт крупнее мельче zoom"),
    (0, "Оформление", "Плотность", "компактный плотный отступы"),
    (0, "Оформление", "Анимации", "движение переходы плавность"),
    (0, "Оформление", "Навигация", "меню боковая панель рельс"),
    (0, "Компоновка", "Ширина панелей", "медиатека вид панели раскладка"),
    (1, "Запуск", "Вместе с системой", "автозагрузка автозапуск windows старт трей свёрнуто"),
    (1, "Запуск", "Эфир при запуске", "автозапуск канал старт вещание"),
    (1, "Выход", "Закрытие окна", "трей свернуть крестик"),
    (1, "Выход", "Подтверждение", "вопрос выход остановка эфира"),
    (2, "Программа передач (EPG)", "XMLTV", "epg телепрограмма iptv плеер расписание дни язык"),
    (10, "Канал", "Имя и аватар", "переименовать название идентификатор логотип картинка каналы"),
    (2, "Частота кадров предпросмотра", "Пресеты", "fps кадры монитор превью preview"),
    (2, "Ретрансляция в локальную сеть", "HLS", "m3u8 порт сеть lan трансляция ссылка"),
    (3, "Уведомления", "Показывать", "карточки всплывающие toast"),
    (3, "Уведомления", "О чём", "сбои ошибки события эфир"),
    (3, "Пороги и тихие часы", "Пороги", "ошибки повтор частота"),
    (3, "Пороги и тихие часы", "Тихие часы", "ночь не беспокоить"),
    (3, "Звук", "Сигнал", "громкость звук уведомления"),
    (4, "Горячие клавиши", "Сочетания", "клавиатура shortcut ctrl alt кнопки"),
    (4, "Горячие клавиши", "Системные сочетания", "клавиатура"),
    (5, "Резервные копии", "Автоматически", "бэкап backup zip архив копия"),
    (5, "Сроки хранения", "Хранить, дней", "логи журнал записи удаление очистка место диск"),
    (6, "Обновления", "Проверять автоматически", "версия github update новая"),
    (7, "Подключение", "Сервер", "сменить сервер выйти войти удалённый логин пароль сеть"),
    (8, "Бот Telegram", "Токен", "telegram телеграм botfather бот"),
    (8, "Чаты", "Id чата", "telegram телеграм группа канал"),
    (8, "Правила", "Когда отправлять", "telegram телеграм сообщения события"),
    (8, "Картинка", "Слои", "telegram телеграм кадр эфира изображение"),
    (9, "О программе", "Версия", "лицензия liverix about"),
];

const CATEGORIES: &[&str] = &[
    "Оформление",
    "Запуск и выход",
    "Сеть и EPG",
    "Уведомления",
    "Горячие клавиши",
    "Хранение",
    "Обновления",
    "Подключение",
    "Telegram",
    "О программе",
    "Канал",
];

/// Hits for `query`: every word must occur in the card, the setting, its
/// words or the category name; one hit per card and setting.
pub fn search(query: &str) -> Vec<(i32, String, String)> {
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_string).collect();
    if words.is_empty() {
        return Vec::new();
    }
    INDEX
        .iter()
        .filter(|(cat, card, setting, extra)| {
            let hay = format!("{card} {setting} {extra} {}", CATEGORIES[*cat as usize]).to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .map(|(cat, card, setting, _)| (*cat, card.to_string(), format!("{} · {setting}", CATEGORIES[*cat as usize])))
        .collect()
}

pub fn connect(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.global::<Settings>().on_search(move |q| {
        let Some(ui) = weak.upgrade() else { return };
        let hits: Vec<SettingsHit> = search(q.as_str())
            .into_iter()
            .map(|(category, title, path)| SettingsHit { category, title: title.into(), path: path.into() })
            .collect();
        ui.global::<Settings>().set_hits(vec_model(hits));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_by_words_in_any_case() {
        assert!(search("ТЁМНАЯ").iter().any(|h| h.1 == "Оформление"));
        assert!(search("бэкап").iter().all(|h| h.0 == 5));
        assert!(search("порт hls").iter().any(|h| h.0 == 2));
        assert!(search("нечто несуществующее").is_empty());
        assert!(search("  ").is_empty());
        assert!(search("аватар").iter().any(|h| h.0 == 10));
        assert!(search("epg").iter().all(|h| h.0 == 2));
    }
}
