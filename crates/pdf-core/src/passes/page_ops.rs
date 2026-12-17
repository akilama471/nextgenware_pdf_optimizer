//! Page removal and rearrangement pass.

use lopdf::{Document, Object, ObjectId};

use crate::config::OptimizationConfig;
use crate::error::PdfError;
use crate::pipeline::{OptimizationPass, PassStats, PipelineContext};

/// Removes deselected pages and rearranges kept pages according to
/// [`OptimizationConfig::page_order`].
pub struct PageSelectionPass;

impl OptimizationPass for PageSelectionPass {
    fn name(&self) -> &'static str {
        "Page Selection & Reorder"
    }

    fn is_enabled(&self, config: &OptimizationConfig) -> bool {
        config.page_order.is_some()
    }

    fn apply(
        &self,
        doc: &mut Document,
        config: &OptimizationConfig,
        ctx: &mut PipelineContext<'_>,
    ) -> Result<PassStats, PdfError> {
        let Some(order) = config.page_order.as_deref() else {
            return Ok(PassStats::default());
        };

        if order.is_empty() {
            return Err(PdfError::InvalidConfig(
                "at least one page must remain in the document".to_owned(),
            ));
        }

        ctx.check_cancelled()?;

        let page_map = doc.get_pages();
        let mut new_kids: Vec<Object> = Vec::with_capacity(order.len());
        let mut kept_ids: Vec<ObjectId> = Vec::with_capacity(order.len());

        for &page_num in order {
            let Some(&page_id) = page_map.get(&page_num) else {
                return Err(PdfError::InvalidConfig(format!(
                    "page {page_num} does not exist in document"
                )));
            };
            new_kids.push(Object::Reference(page_id));
            kept_ids.push(page_id);
        }

        let catalog_id = doc.catalog()?.get(b"Pages")?.as_reference()?;

        // Flatten /Pages /Kids to the root /Pages node so arbitrary reordering
        // works even when the input PDF used a multi-level page tree.
        if let Ok(pages_dict) = doc.get_object_mut(catalog_id).and_then(Object::as_dict_mut) {
            pages_dict.set("Kids", Object::Array(new_kids));
            pages_dict.set("Count", Object::Integer(kept_ids.len() as i64));
        }

        for page_id in &kept_ids {
            if let Ok(page_dict) = doc.get_object_mut(*page_id).and_then(Object::as_dict_mut) {
                page_dict.set("Parent", Object::Reference(catalog_id));
            }
        }

        ctx.report_pass_progress(1.0);

        Ok(PassStats {
            pages_processed: kept_ids.len() as u32,
            objects_modified: 1,
            note: format!("kept {} of {} pages", kept_ids.len(), page_map.len()),
        })
    }
}
