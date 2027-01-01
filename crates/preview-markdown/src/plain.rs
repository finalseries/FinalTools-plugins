use lang::tr;

/// Why a document is shown as it is written. Nothing of it is typeset then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plain {
    /// The file is over [`crate::LONGEST`].
    Size,
    /// Quotes and lists are in each other too deep.
    Blocks,
    /// Emphasis, links and the like are.
    Inline,
    /// There are too many cells in its tables.
    Cells,
    /// What it refers to again and again would be too long, written out.
    Links,
    /// It took too long.
    Time,
    /// It would take too much memory.
    Memory,
    /// Whoever takes it apart failed.
    Broken,
    /// Not all of the file is there.
    Part,
}

impl Plain {
    pub fn text(self) -> &'static str {
        match self {
            Plain::Size => tr!("文件超过 2 MB，没有排版", "The file is larger than 2 MB, so it isn’t formatted."),
            Plain::Blocks => tr!("引用与列表嵌套超过 32 层，没有排版", "Quotes and lists are nested more than 32 levels deep, so the file isn’t formatted."),
            Plain::Inline => tr!("强调、链接等嵌套超过 32 层，没有排版", "Emphasis and links are nested more than 32 levels deep, so the file isn’t formatted."),
            Plain::Cells => tr!("表格超过 100,000 格，没有排版", "A table has more than 100,000 cells, so the file isn’t formatted."),
            Plain::Links => tr!("重复引用的链接展开后超过 8 MB，没有排版", "Repeated link references expand to more than 8 MB, so the file isn’t formatted."),
            Plain::Time => tr!("排版超过 3 秒，已停止", "Formatting took more than 3 seconds and was stopped."),
            Plain::Memory => tr!("排版需要的内存超过上限，没有排版", "Formatting needs too much memory, so the file isn’t formatted."),
            Plain::Broken => tr!("排版时出错，没有排版", "Something went wrong, so the file isn’t formatted."),
            Plain::Part => tr!("文件没有读完整，没有排版", "The file wasn’t read completely, so it isn’t formatted."),
        }
    }
}
