use laravel::auth::{Authenticate, RedirectIfAuthenticated};
use laravel::prelude::*;

use crate::http::handlers::{
    environment_deploys, environment_resets, environment_retries, environments, github, golden_copy_refreshes,
    save_point_restores, save_points, servers, sessions,
};
use crate::http::middleware::ensure_allowed;

pub fn routes(route: &mut Router) {
    route.middleware(RedirectIfAuthenticated).group(|route| {
        route.get("/login", sessions::create);
        route.get("/auth/github/redirect", github::redirect);
        route.get("/auth/github/callback", github::callback);
    });

    route.middleware((Authenticate, ensure_allowed)).group(|route| {
        route.get("/", environments::index);
        route.get("/environments/create", environments::create);
        route.post("/environments", environments::store);
        route.get("/environments/{environment}", environments::show);
        route.delete("/environments/{environment}", environments::destroy);
        route.post("/environments/{environment}/reset", environment_resets::store);
        route.post("/environments/{environment}/deploys", environment_deploys::store);
        route.post("/environments/{environment}/retries", environment_retries::store);
        route.post("/environments/{environment}/save-points", save_points::store);
        route.delete("/save-points/{save_point}", save_points::destroy);
        route.post("/save-points/{save_point}/restore", save_point_restores::store);
        route.get("/servers", servers::index);
        route.post("/servers/{server}/refreshes", golden_copy_refreshes::store);
        route.post("/logout", sessions::destroy);
    });

    route.fallback(async || laravel::abort(404));
}
