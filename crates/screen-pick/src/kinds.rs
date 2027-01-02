//! What a kind of control is called.

use lang::Text;

/// By UI Automation's number. Of one that says nothing to a person, such as a pane, there is no word.
pub fn kind(number: i32) -> &'static str {
    const KINDS: &[(i32, Text)] = &[
        (50000, Text::new("按钮", "Button")),
        (50002, Text::new("复选框", "Checkbox")),
        (50003, Text::new("下拉框", "Drop-down list")),
        (50004, Text::new("输入框", "Text box")),
        (50005, Text::new("链接", "Link")),
        (50006, Text::new("图片", "Image")),
        (50007, Text::new("列表项", "List item")),
        (50008, Text::new("列表", "List")),
        (50009, Text::new("菜单", "Menu")),
        (50010, Text::new("菜单栏", "Menu bar")),
        (50011, Text::new("菜单项", "Menu item")),
        (50012, Text::new("进度条", "Progress bar")),
        (50013, Text::new("单选按钮", "Option button")),
        (50015, Text::new("滑块", "Slider")),
        (50017, Text::new("状态栏", "Status bar")),
        (50018, Text::new("标签栏", "Tabs")),
        (50019, Text::new("标签", "Tab")),
        (50020, Text::new("文字", "Text")),
        (50021, Text::new("工具栏", "Toolbar")),
        (50022, Text::new("提示", "Tooltip")),
        (50023, Text::new("树", "Tree")),
        (50024, Text::new("树的一项", "Tree item")),
        (50028, Text::new("表格", "Table")),
        (50029, Text::new("表格的一项", "Table item")),
        (50030, Text::new("页面", "Page")),
        (50031, Text::new("按钮", "Button")),
        (50032, Text::new("窗口", "Window")),
        (50034, Text::new("表头", "Header")),
        (50036, Text::new("表格", "Table")),
        (50037, Text::new("标题栏", "Title bar")),
    ];
    let found = KINDS.iter().find(|(n, _)| *n == number);
    found.map_or("", |(_, word)| word.s())
}
