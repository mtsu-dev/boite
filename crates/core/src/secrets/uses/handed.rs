//! A command that reads a value, on a system that keeps each conversation in a box of its own.

use super::{KEPT, Loan, how, said, wrong};
use crate::{
    error::{Result, refuse},
    router::Ctx,
};
use api::secrets::Ran;
use host::{Handed, Recipient};
use serde_json::json;
use std::time::Duration;

/// Through the launcher of that system. Without a loan, to see whether the program can run at all.
pub async fn handed(ctx: Ctx, os: &str, to: &Recipient<'_>, limit: Duration, loan: Option<&Loan>) -> Result<Ran> {
    let (known, mut refused) = (&ctx.app.secrets.known, None);
    let mut out = Out { loan, is_gone: false };
    let value = loan.map_or(&[][..], |loan| loan.value.0.as_bytes());
    let may_go = || {
        refused = loan.and_then(|loan| loan.check().err());
        out.is_gone = refused.is_none();
        out.is_gone
    };
    let handed = host::hand(os, to, value, limit, KEPT, may_go).await?;
    if let Some(refused) = refused {
        return Err(refused);
    }
    match handed {
        Handed::Ran(ran) => Ok(said(known, ran)),
        Handed::Unstarted(ran) => {
            out.is_gone = false;
            let Ran { exit_code, stderr, timed_out, .. } = said(known, ran);
            let how = how(exit_code, timed_out);
            let said = if stderr.trim().is_empty() { String::new() } else { format!(": {}", stderr.trim()) };
            let why = format!("the recipient never started (its launcher {how}{said}); the ref was not used");
            Err(wrong("command", "a program the conversation can run", why))
        }
        Handed::Outside => {
            let home = to.home.display();
            let why = format!(
                "this BoiteOS os cannot confirm that the host may run this recipient ({home} is in no project's thread \
                 here); update BoiteOS or add the project (os project add) and retry. The ref was not used"
            );
            Err(wrong("cwd", "a folder BoiteOS maps to this conversation's thread", why))
        }
        Handed::Old(part, ran) => {
            if let Some(loan) = loan {
                loan.keep_for(json!([to.program, to.args, to.folder]));
            }
            let said = said(known, ran).stderr;
            refuse!("BoiteOS version mismatch: update {part} and retry with the same ref ({})", said.trim())
        }
    }
}

/// A value that goes to a program. Whoever stops waiting for that one does not bring it back.
struct Out<'a> {
    loan: Option<&'a Loan>,
    is_gone: bool,
}

impl Drop for Out<'_> {
    fn drop(&mut self) {
        if let Some(loan) = self.loan.filter(|_| self.is_gone) {
            loan.given();
        }
    }
}
