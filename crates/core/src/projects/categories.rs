//! The groups a person puts their projects in: one document, in the order the sidebar has them.

use super::{edit, named};
use crate::{
    error::{Error, Result, refuse},
    store::Tx,
};
use api::{
    DONE, Done,
    projects::{
        AddCategoryParams, CategoriesChanged, Category, CategoryParams, OrderParams, Project, RenameCategoryParams,
        SetCategoryParams,
    },
};

/// The document that lists the categories.
pub const CATEGORIES: &str = "categories";
const LONGEST: usize = 64;

fn categories(tx: &mut Tx, categories: Vec<Category>) -> Result<Vec<Category>> {
    tx.put_document(CATEGORIES, &categories)?;
    tx.emit(&CategoriesChanged { categories: categories.clone() });
    Ok(categories)
}

/// The category of that name, whatever its case.
pub fn same<'a>(categories: &'a [Category], name: &str) -> Option<&'a Category> {
    categories.iter().find(|category| category.name.to_lowercase() == name.to_lowercase())
}

pub fn add_category(tx: &mut Tx, AddCategoryParams { name }: AddCategoryParams) -> Result<Category> {
    let name = named(&name, LONGEST)?;
    let mut all: Vec<Category> = tx.document(CATEGORIES)?;
    if let Some(known) = same(&all, &name) {
        return Ok(known.clone());
    }
    let category = Category { id: String::from_utf8_lossy(&api::random::<24>("cat_")).into(), name };
    all.push(category.clone());
    categories(tx, all)?;
    Ok(category)
}

pub fn rename_category(tx: &mut Tx, asked: RenameCategoryParams) -> Result<Category> {
    let name = named(&asked.name, LONGEST)?;
    let mut all: Vec<Category> = tx.document(CATEGORIES)?;
    if let Some(taken) = same(&all, &name).filter(|taken| taken.id != asked.category_id) {
        refuse!("There is already a category {}.", taken.name);
    }
    let category = all.iter_mut().find(|category| category.id == asked.category_id);
    let category = category.ok_or_else(|| Error::missing("category", &asked.category_id))?;
    category.name = name;
    let category = category.clone();
    categories(tx, all)?;
    Ok(category)
}

/// Its projects stay, in no category.
pub fn remove_category(tx: &mut Tx, CategoryParams { category_id }: CategoryParams) -> Result<Done> {
    let mut all: Vec<Category> = tx.document(CATEGORIES)?;
    all.retain(|category| category.id != category_id);
    categories(tx, all)?;
    for project in tx.rows::<Project>("WHERE data ->> 'category' = ?1", [category_id])? {
        tx.put(&Project { category: None, ..project })?;
    }
    Ok(DONE)
}

pub fn order_categories(tx: &mut Tx, OrderParams { category_ids }: OrderParams) -> Result<Vec<Category>> {
    let mut all: Vec<Category> = tx.document(CATEGORIES)?;
    let place = |category: &Category| category_ids.iter().position(|id| *id == category.id);
    if category_ids.len() != all.len() || !all.iter().all(|category| place(category).is_some()) {
        refuse!("An order names every category once.");
    }
    all.sort_by_key(place);
    categories(tx, all)
}

pub fn set_category(tx: &mut Tx, SetCategoryParams { project_id, category_id }: SetCategoryParams) -> Result<Project> {
    if let Some(id) = &category_id
        && !tx.document::<Vec<Category>>(CATEGORIES)?.iter().any(|category| category.id == *id)
    {
        return Err(Error::missing("category", id));
    }
    edit(tx, project_id, |project| project.category = category_id)
}
