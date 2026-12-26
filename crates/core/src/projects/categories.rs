//! The groups a person puts their projects in: one document, in the order the sidebar has them.

use super::{edit, named, one};
use crate::{
    error::{Error, Result, refuse},
    settings::experiments,
    store::Tx,
    token,
    update::VERSION,
};
use api::{
    DONE, Done, Method,
    projects::{
        AddCategory, AddCategoryParams, CategoriesChanged, Category, CategoryParams, OrderCategories, OrderParams,
        Project, RemoveCategory, RenameCategory, RenameCategoryParams, SetCategory, SetCategoryParams,
    },
};
use serde_json::json;
use std::collections::HashSet;

/// The document that lists the categories.
pub const CATEGORIES: &str = "categories";
const LONGEST: usize = 64;

/// Those there are, for a method that changes them. A release only reads them.
fn known(tx: &Tx, method: &str) -> Result<Vec<Category>> {
    if !experiments::has("project-categories") {
        refuse!(
            { "field": "experiment", "expected": "a build with project categories" },
            "{method}: experiment.project-categories runs in Nightly and Dev builds only, and this is Boite {}",
            *VERSION
        );
    }
    tx.document(CATEGORIES)
}

fn keep(tx: &mut Tx, categories: &[Category]) -> Result<()> {
    tx.put_document(CATEGORIES, &categories)?;
    tx.emit(&CategoriesChanged { categories: categories.into() });
    Ok(())
}

/// The category of that name, whatever its case.
pub fn same<'a>(categories: &'a [Category], name: &str) -> Option<&'a Category> {
    categories.iter().find(|category| category.name.to_lowercase() == name.to_lowercase())
}

fn place(categories: &[Category], id: &str, method: &str) -> Result<usize> {
    categories.iter().position(|category| category.id == id).ok_or_else(|| {
        let data = json!({ "field": "categoryId", "categoryId": id, "expected": "an id projects.categories lists" });
        Error::Gone(format!("{method}.categoryId names no category of this machine: {id}"), data)
    })
}

pub fn add_category(tx: &mut Tx, AddCategoryParams { name }: AddCategoryParams) -> Result<Category> {
    let mut all = known(tx, AddCategory::NAME)?;
    let name = named(AddCategory::NAME, &name, LONGEST)?;
    if let Some(known) = same(&all, &name) {
        return Ok(known.clone());
    }
    let category = Category { id: token::id::<24>("cat_"), name };
    all.push(category.clone());
    keep(tx, &all)?;
    Ok(category)
}

pub fn rename_category(tx: &mut Tx, asked: RenameCategoryParams) -> Result<Category> {
    let mut all = known(tx, RenameCategory::NAME)?;
    let name = named(RenameCategory::NAME, &asked.name, LONGEST)?;
    let place = place(&all, &asked.category_id, RenameCategory::NAME)?;
    if let Some(taken) = same(&all, &name).filter(|taken| taken.id != asked.category_id) {
        refuse!(
            {
                "says": "category-taken", "name": taken.name, "field": "name",
                "expected": "a name no other category has"
            },
            "{}.name is already the category {:?}",
            RenameCategory::NAME, taken.name
        );
    }
    if all[place].name != name {
        all[place].name = name;
        keep(tx, &all)?;
    }
    Ok(all.swap_remove(place))
}

/// Its projects stay, in no category.
pub fn remove_category(tx: &mut Tx, CategoryParams { category_id }: CategoryParams) -> Result<Done> {
    let mut all = known(tx, RemoveCategory::NAME)?;
    all.remove(place(&all, &category_id, RemoveCategory::NAME)?);
    keep(tx, &all)?;
    empty(tx, &category_id)?;
    Ok(DONE)
}

fn empty(tx: &mut Tx, category: &str) -> Result<()> {
    let projects = tx.rows::<Project>("WHERE data ->> 'category' = ?1", [category])?;
    projects.into_iter().try_for_each(|project| tx.put(&Project { category: None, ..project }))
}

/// What became of them in the Boite before this one: those that are another there, and those that are gone.
pub fn follow_categories(tx: &mut Tx, there: Vec<Category>, gone: &[&str]) -> Result<()> {
    let mut all = tx.document::<Vec<Category>>(CATEGORIES)?;
    for one in there {
        match all.iter_mut().find(|known| known.id == one.id) {
            Some(known) => *known = one,
            None => all.push(one),
        }
    }
    all.retain(|one| !gone.contains(&&*one.id));
    keep(tx, &all)?;
    gone.iter().try_for_each(|id| empty(tx, id))
}

pub fn order_categories(tx: &mut Tx, OrderParams { category_ids }: OrderParams) -> Result<Vec<Category>> {
    let mut all = known(tx, OrderCategories::NAME)?;
    let once: HashSet<_> = category_ids.iter().collect();
    if category_ids.len() != all.len() || once.len() != all.len() {
        let expected = "every id projects.categories lists, once each";
        refuse!(
            { "field": "categoryIds", "expected": expected },
            "{}.categoryIds must name {expected}", OrderCategories::NAME
        );
    }
    let places = category_ids.iter().map(|id| place(&all, id, OrderCategories::NAME)).collect::<Result<Vec<_>>>()?;
    if !places.is_sorted() {
        all = places.into_iter().map(|place| all[place].clone()).collect();
        keep(tx, &all)?;
    }
    Ok(all)
}

pub fn set_category(tx: &mut Tx, SetCategoryParams { project_id, category_id }: SetCategoryParams) -> Result<Project> {
    let all = known(tx, SetCategory::NAME)?;
    let project = tx.get::<Project>(project_id)?;
    if let Some(id) = &category_id {
        place(&all, id, SetCategory::NAME)?;
    }
    if project.category == category_id {
        // Whoever asks hears it all the same.
        tx.project_changed(project_id);
        return one(tx, project_id)?.ok_or_else(|| Error::missing("project", project_id));
    }
    edit(tx, project_id, |project| project.category = category_id)
}
