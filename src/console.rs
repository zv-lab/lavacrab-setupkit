use laravel::console::{Console, clap};
use laravel::container::{Inject, Registrar};

use crate::SetupKit;

pub(crate) fn register(app: &mut Registrar) {
    app.commands().add::<Token>();
}

/// Show the token that unlocks the web installer.
#[derive(clap::Parser)]
#[command(name = "setupkit:token")]
struct Token;

#[laravel::console::command]
impl Token {
    async fn handle(self, installer: Inject<SetupKit>, console: &mut Console) -> laravel::Result<()> {
        if installer.is_installed() {
            console.line("The application is already installed.");
            return Ok(());
        }

        let runtime = installer.inner.runtime();
        let token = installer.setup_token()?;
        console.line(format!("Open {}/install and enter this setup token:", runtime.url));
        console.line(token);

        Ok(())
    }
}
