#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompilerArg {
    pub name: String,
    pub description: String,
    pub is_obsolete: bool,
}
