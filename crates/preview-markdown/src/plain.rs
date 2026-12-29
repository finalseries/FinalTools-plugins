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
            Plain::Size => "文件超过 2 MB，没有排版",
            Plain::Blocks => "引用与列表嵌套超过 32 层，没有排版",
            Plain::Inline => "强调、链接等嵌套超过 32 层，没有排版",
            Plain::Cells => "表格超过 100,000 格，没有排版",
            Plain::Links => "重复引用的链接展开后超过 8 MB，没有排版",
            Plain::Time => "排版超过 3 秒，已停止",
            Plain::Memory => "排版需要的内存超过上限，没有排版",
            Plain::Broken => "排版时出错，没有排版",
            Plain::Part => "文件没有读完整，没有排版",
        }
    }
}
