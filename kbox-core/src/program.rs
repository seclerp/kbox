use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ModuleId(pub usize);

pub struct KotlinProgram {
    modules: Vec<KotlinModule>,
    modules_by_names: HashMap<String, ModuleId>,
}

pub struct KotlinModule {
    pub id: ModuleId,
    pub name: String,
    files: Vec<KotlinFile>,
    deps: Vec<ModuleId>,
}

pub struct KotlinFile {
    pub name: String,
    pub contents: String,
}

impl KotlinProgram {
    pub fn new() -> Self {
        Self {
            modules: Vec::new(),
            modules_by_names: HashMap::new(),
        }
    }

    pub fn add_module(&mut self, name: String, files: Vec<KotlinFile>) -> ModuleId {
        let id = ModuleId(self.modules.len());
        self.modules_by_names.insert(name.clone(), id);
        self.modules.push(KotlinModule {
            id,
            name,
            files,
            deps: Vec::new(),
        });
        id
    }

    pub fn add_dependency(&mut self, from: ModuleId, to: ModuleId) {
        if let Some(module) = self.modules.get_mut(from.0) {
            module.deps.push(to);
        }
    }

    pub fn modules(&self) -> &[KotlinModule] {
        self.modules.as_slice()
    }

    #[inline]
    pub fn get_module(&self, id: ModuleId) -> Option<&KotlinModule> {
        self.modules.get(id.0)
    }

    #[inline]
    pub fn get_module_by_name(&self, name: &str) -> Option<&KotlinModule> {
        self.modules_by_names
            .get(name)
            .and_then(|&id| self.get_module(id))
    }

    /// Ergonomic iterator over resolved dependencies
    pub fn dependencies_of(&self, id: ModuleId) -> impl Iterator<Item = &KotlinModule> {
        self.get_module(id)
            .into_iter()
            .flat_map(|m| m.deps.iter())
            .filter_map(|&dep_id| self.get_module(dep_id))
    }
}

impl Default for KotlinProgram {
    fn default() -> Self {
        Self::new()
    }
}

impl KotlinModule {
    pub fn files(&self) -> &[KotlinFile] {
        self.files.as_slice()
    }
}
