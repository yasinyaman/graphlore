//! Route goldens: the full path of each route, joined across files from the
//! prefixes of the routers it is mounted under, and the `handles` edge to its
//! handler.

use std::collections::BTreeSet;
use std::path::PathBuf;

use graphlore_engine::{build_graph, BuildOptions};
use serde_json::Value;

fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("graphlore-http-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (rel, src) in files {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, src).unwrap();
    }
    dir
}

/// `(route label, handler label)` of every `handles` edge, and the graph.
fn routes(name: &str, files: &[(&str, &str)]) -> (BTreeSet<(String, String)>, Value) {
    let dir = project(name, files);
    let (g, _) = build_graph(&BuildOptions::new(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let label = |id: &str| {
        g["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"] == id)
            .map(|n| n["label"].as_str().unwrap().to_string())
            .unwrap_or_else(|| format!("?{id}"))
    };
    let out = g["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["relation"] == "handles")
        .map(|e| (label(e["source"].as_str().unwrap()), label(e["target"].as_str().unwrap())))
        .collect();
    (out, g)
}

#[track_caller]
fn has(got: &BTreeSet<(String, String)>, want: &[(&str, &str)]) {
    for (r, h) in want {
        assert!(got.contains(&(r.to_string(), h.to_string())), "missing {r} -> {h} in {got:#?}");
    }
}

#[test]
fn fastapi_prefixes_across_files() {
    let (got, g) = routes(
        "fastapi",
        &[
            (
                "app/core/config.py",
                "class Settings:\n    API_V1_STR: str = \"/api/v1\"\n\n\nsettings = Settings()\n",
            ),
            (
                "app/api/routes/users.py",
                "from fastapi import APIRouter\n\nrouter = APIRouter(prefix=\"/users\", tags=[\"users\"])\n\n\n@router.get(\"/{user_id}\")\ndef read_user(user_id: int):\n    return user_id\n\n\n@router.post(\"/\")\ndef create_user():\n    return 1\n",
            ),
            (
                "app/api/main.py",
                "from fastapi import APIRouter\n\nfrom app.api.routes import users\n\napi_router = APIRouter()\napi_router.include_router(users.router)\n",
            ),
            (
                "app/main.py",
                "from fastapi import FastAPI\n\nfrom app.api.main import api_router\nfrom app.core.config import settings\n\napp = FastAPI()\napp.include_router(api_router, prefix=settings.API_V1_STR)\n\n\n@app.get(\"/health\")\ndef health():\n    return \"ok\"\n",
            ),
        ],
    );
    has(
        &got,
        &[
            ("GET /api/v1/users/{user_id}", "read_user()"),
            ("POST /api/v1/users", "create_user()"),
            ("GET /health", "health()"),
        ],
    );
    let r = g["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["label"] == "GET /api/v1/users/{user_id}")
        .unwrap();
    assert_eq!(r["type"], "route");
    assert_eq!(r["key"], "GET /api/v1/users/{}");
    assert_eq!(r["framework"], "fastapi");
    assert_eq!(r["source_file"], "app/api/routes/users.py");
    assert!(r.get("prefix_unresolved").is_none());
}

/// Starlette's route table (`Route.__init__` of `starlette/routing.py`): the
/// methods written, else GET for a function and every method for a class
/// (an `HTTPEndpoint`); each path under the `Mount` calls it is written in.
#[test]
fn starlette_route_table_and_mounts() {
    let (got, _) = routes(
        "starlette",
        &[(
            "svc/rest.py",
            "from starlette.applications import Starlette\nfrom starlette.endpoints import HTTPEndpoint\nfrom starlette.routing import Mount, Route\n\n\nclass Items(HTTPEndpoint):\n    async def get(self, request):\n        return None\n\n\ndef rest_routes(retriever):\n    async def search(request):\n        return retriever\n\n    async def health(request):\n        return None\n\n    return [\n        Route(\"/v1/search\", search, methods=[\"POST\"]),\n        Route(\"/health\", endpoint=health),\n        Mount(\"/admin\", routes=[Route(\"/items\", Items)]),\n        Route(prefix() + \"/x\", health),\n    ]\n\n\ndef prefix():\n    return \"/p\"\n\n\napp = Starlette(routes=rest_routes(None))\n",
        )],
    );
    has(
        &got,
        &[
            ("POST /v1/search", "search()"),
            ("GET /health", "health()"),
            ("ANY /admin/items", "Items"),
        ],
    );
    // a path the source does not write is no route
    assert_eq!(got.len(), 3, "{got:#?}");
}

#[test]
fn flask_blueprint_and_django() {
    let (got, _) = routes(
        "flask",
        &[
            (
                "shop/views.py",
                "from flask import Blueprint\n\nbp = Blueprint(\"shop\", __name__, url_prefix=\"/shop\")\n\n\n@bp.route(\"/items\", methods=[\"GET\", \"POST\"])\ndef items():\n    return []\n",
            ),
            (
                "shop/app.py",
                "from flask import Flask\n\nfrom shop.views import bp\n\napp = Flask(__name__)\napp.register_blueprint(bp, url_prefix=\"/v2\")\n",
            ),
            (
                "site/urls.py",
                "from django.urls import path\n\nfrom site import views\n\nurlpatterns = [path(\"about/\", views.about)]\n",
            ),
            ("site/views.py", "def about(request):\n    return None\n"),
        ],
    );
    has(
        &got,
        &[
            ("GET /v2/shop/items", "items()"),
            ("POST /v2/shop/items", "items()"),
            ("ANY /about", "about()"),
        ],
    );
}

#[test]
fn express_mounts_and_nest_global_prefix() {
    let (got, _) = routes(
        "express",
        &[
            (
                "server/routes/users.js",
                "const express = require('express');\nconst router = express.Router();\n\nfunction listUsers(req, res) {\n  res.json([]);\n}\n\nrouter.get('/', listUsers);\nrouter.get('/:id', function show(req, res) {\n  res.json({});\n});\n\nmodule.exports = router;\n",
            ),
            (
                "server/app.js",
                "const express = require('express');\nconst app = express();\n\napp.use('/api/users', require('./routes/users'));\n",
            ),
            (
                "nest/src/cats.controller.ts",
                "import { Controller, Get } from '@nestjs/common';\n\n@Controller('cats')\nexport class CatsController {\n  @Get(':id')\n  findOne() {\n    return 1;\n  }\n}\n",
            ),
            (
                "nest/src/main.ts",
                "import { NestFactory } from '@nestjs/core';\n\nasync function bootstrap() {\n  const app = await NestFactory.create(AppModule);\n  app.setGlobalPrefix('api');\n}\n",
            ),
        ],
    );
    has(&got, &[("GET /api/users", "listUsers()"), ("GET /api/cats/:id", ".findOne()")]);
    assert!(
        got.iter().any(|(r, _)| r == "GET /api/users/:id"),
        "the inline handler's route: {got:#?}"
    );
}

#[test]
fn express_routes_registered_in_a_class_method() {
    // vscode's in-process MCP server: express loaded in a method, its routes
    // registered there; a request through a field of the class is no route
    let (got, g) = routes(
        "express-class",
        &[(
            "src/inProcHttpServer.ts",
            "import type * as express from 'express';\n\nexport class InProcHttpServer {\n  private client: any;\n\n  async start(): Promise<void> {\n    const app = (await import('express')).default();\n    app.post('/mcp', (req, res) => this.handle(req, res));\n    app.get('/mcp', handleGet);\n    app.delete('/mcp', handleDelete);\n    this.client.get('/status', () => 1);\n  }\n}\n\nfunction handleGet(req: express.Request, res: express.Response) {}\nfunction handleDelete(req: express.Request, res: express.Response) {}\n",
        )],
    );
    has(&got, &[("GET /mcp", "handleGet()"), ("DELETE /mcp", "handleDelete()")]);
    let labels: BTreeSet<&str> = g["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["type"] == "route")
        .filter_map(|n| n["label"].as_str())
        .collect();
    assert!(labels.contains("POST /mcp"), "{labels:#?}");
    assert!(!labels.iter().any(|l| l.contains("/status")), "{labels:#?}");
}

/// `(source label, route label, confidence)` of every `http_calls` edge.
fn calls(g: &Value) -> BTreeSet<(String, String, String)> {
    let label = |id: &str| {
        g["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"] == id)
            .map(|n| n["label"].as_str().unwrap().to_string())
            .unwrap_or_else(|| format!("?{id}"))
    };
    g["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["relation"] == "http_calls")
        .map(|e| {
            (
                label(e["source"].as_str().unwrap()),
                label(e["target"].as_str().unwrap()),
                e["confidence"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

#[test]
fn generated_sdk_reaches_fastapi_handlers() {
    let (_, g) = routes(
        "sdk",
        &[
            (
                "backend/app/api/routes/users.py",
                "from fastapi import APIRouter\n\nrouter = APIRouter(prefix=\"/users\")\n\n\n@router.get(\"/{user_id}\")\ndef read_user(user_id: int):\n    return user_id\n\n\n@router.get(\"/\")\ndef read_users():\n    return []\n",
            ),
            (
                "backend/app/main.py",
                "from fastapi import FastAPI\n\nfrom app.api.routes import users\n\napp = FastAPI()\napp.include_router(users.router, prefix=\"/api/v1\")\n",
            ),
            (
                "frontend/src/client/sdk.gen.ts",
                "import { client } from './client.gen';\n\nexport class UsersService {\n  public static readUserById(options: any) {\n    return (options.client ?? client).get({\n      responseType: 'json',\n      url: '/api/v1/users/{user_id}',\n      ...options,\n    });\n  }\n\n  public static readUsers(options?: any) {\n    return (options?.client ?? client).get({ url: '/api/v1/users/', ...options });\n  }\n}\n",
            ),
        ],
    );
    let got = calls(&g);
    for (s, r) in
        [(".readUserById()", "GET /api/v1/users/{user_id}"), (".readUsers()", "GET /api/v1/users")]
    {
        assert!(
            got.contains(&(s.to_string(), r.to_string(), "EXTRACTED".to_string())),
            "missing {s} -> {r} in {got:#?}"
        );
    }
    assert_eq!(g["graph"]["engine"], "graphlore");
}

#[test]
fn fetch_axios_and_python_clients() {
    let (_, g) = routes(
        "clients",
        &[
            (
                "server/app.js",
                "const express = require('express');\nconst app = express();\n\nfunction removeUser(req, res) {\n  res.end();\n}\n\nfunction listUsers(req, res) {\n  res.json([]);\n}\n\napp.delete('/api/users/:id', removeUser);\napp.get('/api/users', listUsers);\n",
            ),
            (
                "web/api.js",
                "import axios from 'axios';\n\nexport const api = axios.create({ baseURL: '/api' });\n\nexport function users() {\n  return api.get('/users');\n}\n\nexport function remove(id) {\n  return fetch(`/api/users/${id}`, { method: 'DELETE' });\n}\n\nexport function removeSeven() {\n  return fetch('/api/users/7', { method: 'DELETE' });\n}\n\nexport function elsewhere() {\n  return fetch('https://example.com/api/users');\n}\n",
            ),
            (
                "tools/check.py",
                "import requests\n\n\ndef check():\n    return requests.get(\"http://localhost:3000/api/users\")\n",
            ),
            (
                "tests/test_users.py",
                "import requests\n\n\ndef test_users():\n    requests.get(\"http://localhost:3000/api/users\")\n",
            ),
        ],
    );
    let got = calls(&g);
    for (s, r, c) in [
        ("users()", "GET /api/users", "EXTRACTED"),
        ("remove()", "DELETE /api/users/:id", "EXTRACTED"),
        ("removeSeven()", "DELETE /api/users/:id", "INFERRED"),
        ("check()", "GET /api/users", "EXTRACTED"),
    ] {
        assert!(
            got.contains(&(s.to_string(), r.to_string(), c.to_string())),
            "missing {s} -> {r} ({c}) in {got:#?}"
        );
    }
    assert!(!got.iter().any(|(s, _, _)| s == "elsewhere()" || s == "test_users()"), "{got:#?}");
}

#[test]
fn vue_component_requests_through_local_constants() {
    let (_, g) = routes(
        "vue",
        &[
            (
                "server/app.py",
                "from flask import Flask\n\napp = Flask(__name__)\n\n\n@app.route('/books', methods=['GET', 'POST'])\ndef all_books():\n    return {}\n\n\n@app.route('/books/<book_id>', methods=['PUT', 'DELETE'])\ndef single_book(book_id):\n    return {}\n",
            ),
            (
                "client/src/components/Books.vue",
                "<template>\n  <div>\n    <button @click=\"getBooks\">Load</button>\n    <p>axios.get('/books')</p>\n  </div>\n</template>\n\n<script>\nimport axios from 'axios';\n\nexport default {\n  methods: {\n    getBooks() {\n      const path = 'http://localhost:5001/books';\n      return axios.get(path);\n    },\n    removeBook(bookID) {\n      const path = `http://localhost:5001/books/${bookID}`;\n      return axios.delete(path);\n    },\n    hidden(path) {\n      return axios.put(path);\n    },\n    changed() {\n      let path = '/nowhere';\n      path = 'http://localhost:5001/books';\n      return axios.post(path);\n    },\n  },\n};\n</script>\n\n<style>\n.books { color: red; }\n</style>\n",
            ),
        ],
    );
    let got = calls(&g);
    has_call(
        &got,
        &[
            (".getBooks()", "GET /books", "EXTRACTED"),
            (".removeBook()", "DELETE /books/<book_id>", "EXTRACTED"),
        ],
    );
    // a parameter hides nothing it can be given; a `let` can be reassigned
    assert!(!got.iter().any(|(s, _, _)| s == ".hidden()" || s == ".changed()"), "{got:#?}");
    // the template is not script: its text requests nothing
    assert_eq!(got.len(), 2, "{got:#?}");
}

#[track_caller]
fn has_call(got: &BTreeSet<(String, String, String)>, want: &[(&str, &str, &str)]) {
    for (s, r, c) in want {
        assert!(
            got.contains(&(s.to_string(), r.to_string(), c.to_string())),
            "missing {s} -> {r} ({c}) in {got:#?}"
        );
    }
}

#[test]
fn spring_controllers_and_feign_clients() {
    let (got, g) = routes(
        "spring",
        &[
            (
                "src/main/java/app/OwnerController.java",
                "package app;\n\nimport org.springframework.web.bind.annotation.*;\n\n@RestController\n@RequestMapping(\"/api/owners\")\nclass OwnerController {\n    @GetMapping(\"/{id}\")\n    public Owner show(@PathVariable int id) { return null; }\n\n    @RequestMapping(value = \"/{id}\", method = {RequestMethod.PUT, RequestMethod.PATCH}, produces = \"application/json\")\n    public Owner update(@PathVariable int id) { return null; }\n}\n",
            ),
            (
                "src/main/kotlin/app/client/OwnerClient.kt",
                "package app.client\n\nimport feign.Param\nimport feign.RequestLine\n\ninterface OwnerClient {\n    @RequestLine(\"GET /api/owners/{id}\")\n    fun owner(@Param(\"id\") id: Int): Owner\n}\n",
            ),
            (
                "src/main/java/app/PetsApi.java",
                "package app;\n\nimport org.springframework.cloud.openfeign.FeignClient;\nimport org.springframework.web.bind.annotation.*;\n\n@FeignClient(\"pets\")\ninterface PetsApi {\n    @PutMapping(\"/api/owners/{id}\")\n    void save(@PathVariable int id);\n}\n",
            ),
        ],
    );
    has(
        &got,
        &[
            ("GET /api/owners/{id}", ".show()"),
            ("PUT /api/owners/{id}", ".update()"),
            ("PATCH /api/owners/{id}", ".update()"),
        ],
    );
    // a @FeignClient interface's mapping is a request, not a route
    assert_eq!(got.len(), 3, "{got:#?}");
    has_call(
        &calls(&g),
        &[
            (".owner()", "GET /api/owners/{id}", "EXTRACTED"),
            (".save()", "PUT /api/owners/{id}", "EXTRACTED"),
        ],
    );
}

#[test]
fn jaxrs_resources_and_retrofit_interfaces() {
    let (got, g) = routes(
        "jaxrs",
        &[
            (
                "src/main/java/app/TagsResource.java",
                "package app;\n\nimport jakarta.ws.rs.GET;\nimport jakarta.ws.rs.Path;\n\n@Path(\"/tags\")\npublic class TagsResource {\n    @GET\n    public String all() { return \"\"; }\n\n    @GET\n    @Path(\"/{name}\")\n    public String one(String name) { return name; }\n}\n",
            ),
            (
                "android/src/main/java/app/TagsService.java",
                "package app;\n\nimport retrofit2.Call;\nimport retrofit2.http.GET;\nimport retrofit2.http.Path;\n\npublic interface TagsService {\n    @GET(\"tags/{name}\")\n    Call<String> tag(@Path(\"name\") String name);\n}\n",
            ),
        ],
    );
    has(&got, &[("GET /tags", ".all()"), ("GET /tags/{name}", ".one()")]);
    assert_eq!(got.len(), 2, "a Retrofit interface declares no route: {got:#?}");
    has_call(&calls(&g), &[(".tag()", "GET /tags/{name}", "EXTRACTED")]);
}

#[test]
fn ktor_nested_routes_and_their_controllers() {
    let (got, _) = routes(
        "ktor",
        &[
            (
                "src/main/kotlin/app/Router.kt",
                "package app\n\nimport io.ktor.routing.Routing\nimport io.ktor.routing.get\nimport io.ktor.routing.post\nimport io.ktor.routing.route\n\nfun Routing.users(userController: UserController) {\n    route(\"users\") {\n        post { userController.register(this.context) }\n        post(\"login\") { userController.login(this.context) }\n        route(\"{id}\") {\n            get { userController.show(this.context) }\n        }\n    }\n}\n",
            ),
            (
                "src/main/kotlin/app/UserController.kt",
                "package app\n\nclass UserController {\n    fun register(ctx: Any) {}\n    fun login(ctx: Any) {}\n    fun show(ctx: Any) {}\n}\n",
            ),
        ],
    );
    has(
        &got,
        &[
            ("POST /users", ".register()"),
            ("POST /users/login", ".login()"),
            ("GET /users/{id}", ".show()"),
        ],
    );
}

#[test]
fn aspnet_controllers_minimal_apis_and_http_client() {
    let (got, g) = routes(
        "aspnet",
        &[
            (
                "Api/Controllers/TodosController.cs",
                "using Microsoft.AspNetCore.Mvc;\n\n[ApiController]\n[Route(\"api/[controller]\")]\npublic class TodosController : ControllerBase\n{\n    [HttpGet(\"{id}\")]\n    public IActionResult Get(int id) => Ok();\n\n    [HttpPost(\"~/archive\")]\n    public IActionResult Archive() => Ok();\n}\n",
            ),
            (
                "Api/UsersApi.cs",
                "public static class UsersApi\n{\n    public static void MapUsers(this IEndpointRouteBuilder routes)\n    {\n        var group = routes.MapGroup(\"/users\");\n        group.MapGet(\"/{id}\", (int id) => UserService.Find(id));\n        routes.MapGroup(\"/admin\").MapDelete(\"/{id}\", RemoveUser);\n    }\n\n    public static void MapOther(this IEndpointRouteBuilder routes)\n    {\n        var group = routes.MapGroup(\"/other\");\n        group.MapPost(\"/\", () => 1);\n    }\n\n    static void RemoveUser(int id) {}\n}\n\npublic class UserService\n{\n    public static object Find(int id) => null;\n}\n",
            ),
            (
                "Web/UsersClient.cs",
                "public class UsersClient(HttpClient client)\n{\n    public async Task<User?> GetUserAsync(int id)\n    {\n        return await client.GetFromJsonAsync<User>($\"users/{id}\");\n    }\n\n    public async Task ArchiveAsync()\n    {\n        await client.SendAsync(new HttpRequestMessage(HttpMethod.Post, \"/archive\"));\n    }\n}\n",
            ),
            (
                "Web/Cache.cs",
                "public class Cache(IDistributedCache cache)\n{\n    public Task<byte[]?> Load() => cache.GetAsync(\"users\");\n}\n",
            ),
        ],
    );
    has(
        &got,
        &[
            ("GET /api/Todos/{id}", ".Get()"),
            ("POST /archive", ".Archive()"),
            ("GET /users/{id}", ".Find()"),
            ("DELETE /admin/{id}", ".RemoveUser()"),
            ("POST /other", ".MapOther()"),
        ],
    );
    let c = calls(&g);
    has_call(
        &c,
        &[
            (".GetUserAsync()", "GET /users/{id}", "EXTRACTED"),
            (".ArchiveAsync()", "POST /archive", "EXTRACTED"),
        ],
    );
    assert!(!c.iter().any(|(s, _, _)| s == ".Load()"), "a cache is not an HTTP client: {c:#?}");
}

#[test]
fn gin_groups_across_files_and_chi_lambdas() {
    let (got, g) = routes(
        "gin",
        &[
            ("go.mod", "module example.com/app\n\ngo 1.22\n"),
            (
                "routes/main.go",
                "package routes\n\nimport \"github.com/gin-gonic/gin\"\n\nvar router = gin.Default()\n\nfunc getRoutes() {\n\tv1 := router.Group(\"/v1\")\n\taddUserRoutes(v1)\n\tv2 := router.Group(\"/v2\")\n\taddUserRoutes(v2)\n\trouter.GET(\"/health\", health)\n}\n\nfunc health(c *gin.Context) {}\n",
            ),
            (
                "routes/users.go",
                "package routes\n\nimport \"github.com/gin-gonic/gin\"\n\nfunc addUserRoutes(rg *gin.RouterGroup) {\n\tusers := rg.Group(\"/users\")\n\tusers.GET(\"comments\", listComments)\n\tusers.POST(\"/\", func(c *gin.Context) { createUser(c) })\n}\n\nfunc listComments(c *gin.Context) {}\n\nfunc createUser(c *gin.Context) {}\n",
            ),
            (
                "api/router.go",
                "package api\n\nimport (\n\t\"net/http\"\n\n\t\"github.com/go-chi/chi/v5\"\n)\n\nfunc Router() http.Handler {\n\tr := chi.NewRouter()\n\tr.Route(\"/api\", func(r chi.Router) {\n\t\tr.Get(\"/items/{id}\", getItem)\n\t})\n\treturn r\n}\n\nfunc getItem(w http.ResponseWriter, r *http.Request) {}\n",
            ),
            (
                "cmd/check/main.go",
                "package main\n\nimport \"net/http\"\n\nfunc main() {\n\thttp.Get(\"http://localhost:8080/v1/users/comments\")\n}\n",
            ),
        ],
    );
    has(
        &got,
        &[
            ("GET /v1/users/comments", "listComments()"),
            ("GET /v2/users/comments", "listComments()"),
            ("POST /v1/users", "createUser()"),
            ("GET /health", "health()"),
            ("GET /api/items/{id}", "getItem()"),
        ],
    );
    has_call(&calls(&g), &[("main()", "GET /v1/users/comments", "EXTRACTED")]);
}

#[test]
fn axum_nest_across_files_and_actix_configure() {
    let (got, _) = routes(
        "axum",
        &[
            ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\n"),
            (
                "src/main.rs",
                "mod users;\n\nuse axum::{routing::get, Router};\n\nfn app() -> Router {\n    Router::new()\n        .route(\"/health\", get(health))\n        .nest(\"/api\", users::router())\n}\n\nasync fn health() {}\n",
            ),
            (
                "src/users.rs",
                "use axum::{routing::{get, post}, Router};\n\npub fn router() -> Router {\n    Router::new().route(\"/users/:id\", get(show_user).post(update_user))\n}\n\nasync fn show_user() {}\n\nasync fn update_user() {}\n",
            ),
            (
                "web/src/lib.rs",
                "use actix_web::{web, App};\n\n#[actix_web::get(\"/ping\")]\nasync fn ping() {}\n\npub fn app() {\n    App::new().service(web::scope(\"/v1\").configure(routes));\n}\n\nfn routes(cfg: &mut web::ServiceConfig) {\n    cfg.service(web::resource(\"items\").route(web::post().to(add_item)));\n}\n\nasync fn add_item() {}\n",
            ),
        ],
    );
    has(
        &got,
        &[
            ("GET /health", "health()"),
            ("GET /api/users/:id", "show_user()"),
            ("POST /api/users/:id", "update_user()"),
            ("GET /ping", "ping()"),
            ("POST /v1/items", "add_item()"),
        ],
    );
}

#[test]
fn rails_routes_reach_controller_actions() {
    let (got, g) = routes(
        "rails",
        &[
            (
                "config/routes.rb",
                "Rails.application.routes.draw do\n  namespace :api do\n    resource :user, only: [:show]\n    resources :articles, param: :slug, only: [:index, :show] do\n      get :feed, on: :collection\n    end\n  end\n  get 'about', to: 'pages#about'\nend\n",
            ),
            (
                "app/controllers/api/users_controller.rb",
                "module Api\n  class UsersController < ApplicationController\n    def show; end\n  end\nend\n",
            ),
            (
                "app/controllers/api/articles_controller.rb",
                "module Api\n  class ArticlesController < ApplicationController\n    def index; end\n    def show; end\n    def feed; end\n  end\nend\n",
            ),
            ("app/controllers/pages_controller.rb", "class PagesController < ApplicationController\n  def about; end\nend\n"),
            ("spec/requests/articles_spec.rb", "describe 'articles' do\n  it 'lists' do\n    get '/api/articles'\n  end\nend\n"),
        ],
    );
    has(
        &got,
        &[
            ("GET /api/user", ".show()"),
            ("GET /api/articles", ".index()"),
            ("GET /api/articles/:slug", ".show()"),
            ("GET /api/articles/feed", ".feed()"),
            ("GET /about", ".about()"),
        ],
    );
    assert_eq!(g["graph"]["engine"], "graphlore");
    assert!(calls(&g).is_empty(), "a request spec is counted, not linked");
}

#[test]
fn laravel_route_files_and_symfony_attributes() {
    let (got, _) = routes(
        "laravel",
        &[
            (
                "app/Providers/RouteServiceProvider.php",
                "<?php\nnamespace App\\Providers;\n\nuse Illuminate\\Support\\Facades\\Route;\n\nclass RouteServiceProvider\n{\n    public function boot()\n    {\n        Route::prefix('api')->middleware('api')->group(base_path('routes/api.php'));\n    }\n}\n",
            ),
            (
                "routes/api.php",
                "<?php\nuse Illuminate\\Support\\Facades\\Route;\nuse App\\Http\\Controllers\\UserController;\nuse App\\Http\\Controllers\\ArticleController;\n\nRoute::prefix('users')->group(function () {\n    Route::post('login', [UserController::class, 'login']);\n});\nRoute::apiResource('articles', ArticleController::class)->only(['index', 'show']);\n",
            ),
            (
                "app/Http/Controllers/UserController.php",
                "<?php\nnamespace App\\Http\\Controllers;\n\nclass UserController\n{\n    public function login() {}\n}\n",
            ),
            (
                "app/Http/Controllers/ArticleController.php",
                "<?php\nnamespace App\\Http\\Controllers;\n\nclass ArticleController\n{\n    public function index() {}\n    public function show() {}\n}\n",
            ),
            (
                "src/Controller/BlogController.php",
                "<?php\nnamespace App\\Controller;\n\nuse Symfony\\Component\\Routing\\Attribute\\Route;\n\n#[Route('/blog')]\nclass BlogController\n{\n    #[Route('/{slug}', name: 'post', methods: ['GET'])]\n    public function post() {}\n}\n",
            ),
        ],
    );
    has(
        &got,
        &[
            ("POST /api/users/login", ".login()"),
            ("GET /api/articles", ".index()"),
            ("GET /api/articles/{id}", ".show()"),
            ("GET /blog/{slug}", ".post()"),
        ],
    );
}

#[test]
fn paths_that_slug_alike_keep_their_own_nodes() {
    // `/` and `/*` give one slug: each route still has its node and handler
    let (got, g) = routes(
        "slugs",
        &[(
            "app.js",
            "const express = require('express');\nconst app = express();\n\nfunction home(req, res) {}\nfunction rest(req, res) {}\n\napp.get('/', home);\napp.get('/*', rest);\n",
        )],
    );
    has(&got, &[("GET /", "home()"), ("GET /*", "rest()")]);
    let ids: BTreeSet<&str> = g["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["type"] == "route")
        .map(|n| n["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), 2, "{ids:?}");
}

#[test]
fn a_framework_taken_by_relative_path_in_its_own_repository() {
    let files: &[(&str, &str)] = &[
        ("package.json", "{ \"name\": \"express\", \"main\": \"index.js\" }\n"),
        ("index.js", "module.exports = require('./lib/express');\n"),
        ("lib/express.js", "exports = module.exports = function createApplication() {};\n"),
        (
            "examples/hello/index.js",
            "var express = require('../../');\nvar app = express();\n\napp.get('/hello', function (req, res) {\n  res.send('hi');\n});\n",
        ),
    ];
    let (got, _) = routes("own-framework", files);
    assert!(got.iter().any(|(r, _)| r == "GET /hello"), "{got:#?}");
    // the same file in a package of another name registers nothing
    let mut other = files.to_vec();
    other[0] = ("package.json", "{ \"name\": \"toolbox\" }\n");
    let (got, _) = routes("own-other", &other);
    assert!(got.is_empty(), "{got:#?}");
}

/// Rocket: `#[get("/<id>")]` on a handler, and `.mount("/api", routes![…])`
/// putting a prefix on the handlers it lists, in another module too; a verb
/// attribute in a file that uses no Rocket is no Rocket route.
#[test]
fn rocket_routes_and_mounts_across_files() {
    let (got, g) = routes(
        "rocket",
        &[
            ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\n"),
            (
                "src/main.rs",
                "mod users;\n\nuse rocket::{get, launch, routes};\n\n#[get(\"/\")]\nfn index() -> &'static str { \"hi\" }\n\n#[launch]\nfn rocket() -> _ {\n    rocket::build()\n        .mount(\"/\", routes![index])\n        .mount(\"/api\", routes![users::show, users::create])\n}\n",
            ),
            (
                "src/users.rs",
                "use rocket::{get, post};\n\n#[get(\"/users/<id>\")]\npub fn show(id: u32) -> String { id.to_string() }\n\n#[post(\"/users\", data = \"<body>\")]\npub fn create(body: String) -> String { body }\n",
            ),
        ],
    );
    has(
        &got,
        &[("GET /", "index()"), ("GET /api/users/<id>", "show()"), ("POST /api/users", "create()")],
    );
    let frameworks: BTreeSet<String> = g["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n["framework"].as_str().map(str::to_string))
        .collect();
    assert!(frameworks.contains("rocket"), "{frameworks:?}");
}

/// Vapor: verb methods with the path as literal components, a group bound
/// to a name, a `group` closure, and a `RouteCollection` registered from
/// another file (its `boot` parameter is the router it is registered on);
/// Alamofire's `AF.request` reaches the route.
#[test]
fn vapor_routes_groups_and_collections() {
    let (got, g) = routes(
        "vapor",
        &[
            (
                "Sources/App/routes.swift",
                "import Vapor\n\nfunc routes(_ app: Application) throws {\n    app.get(\"hello\", \":name\") { req in \"hi\" }\n    let api = app.grouped(\"api\")\n    api.post(\"login\", use: login)\n    api.group(\"admin\") { admin in\n        admin.delete(\"cache\", use: clearCache)\n    }\n    try api.register(collection: TodoController())\n}\n\nfunc login(req: Request) -> String { \"\" }\n\nfunc clearCache(req: Request) -> String { \"\" }\n",
            ),
            (
                "Sources/App/TodoController.swift",
                "import Vapor\n\nstruct TodoController: RouteCollection {\n    func boot(routes: RoutesBuilder) throws {\n        let todos = routes.grouped(\"todos\")\n        todos.get(use: index)\n        todos.on(.PATCH, \":id\", use: update)\n    }\n\n    func index(req: Request) -> String { \"\" }\n\n    func update(req: Request) -> String { \"\" }\n}\n",
            ),
            (
                "Sources/Client/Api.swift",
                "import Alamofire\n\nfunc fetchTodos() {\n    AF.request(\"http://localhost:8080/api/todos\")\n}\n",
            ),
        ],
    );
    has(
        &got,
        &[
            ("GET /hello/:name", "routes()"),
            ("POST /api/login", "login()"),
            ("DELETE /api/admin/cache", "clearCache()"),
            ("GET /api/todos", ".index()"),
            ("PATCH /api/todos/:id", ".update()"),
        ],
    );
    let links: Vec<(String, String)> = calls(&g).into_iter().map(|(a, b, _)| (a, b)).collect();
    assert!(
        links.iter().any(|(from, to)| from.contains("fetchTodos") && to.contains("/api/todos")),
        "{links:?}"
    );
}

/// Scala: cask's `@cask.get("/x")` on a method, http4s's `case GET -> Root
/// / "users" / IntVar(id) =>` (its handler the project function the case
/// calls), and requests-scala's `requests.get(url)` reaching a route.
#[test]
fn scala_cask_http4s_and_requests() {
    let (got, g) = routes(
        "scala",
        &[
            (
                "app/App.scala",
                "object App extends cask.MainRoutes {\n  @cask.get(\"/hello/:name\")\n  def hello(name: String) = s\"hi $name\"\n\n  @cask.route(\"/items\", methods = Seq(\"get\", \"post\"))\n  def items(request: cask.Request) = \"x\"\n\n  initialize()\n}\n",
            ),
            (
                "svc/Users.scala",
                "import org.http4s._\nimport org.http4s.dsl.io._\n\nobject Users {\n  val routes = HttpRoutes.of[IO] {\n    case GET -> Root / \"users\" / IntVar(id) => Ok(\"x\")\n    case req @ POST -> Root / \"users\" => create(req)\n  }\n\n  def create(req: Request[IO]) = Ok(\"made\")\n}\n",
            ),
            (
                "client/Client.scala",
                "object Client {\n  def fetch() = requests.get(\"http://localhost:8080/users/7\")\n}\n",
            ),
        ],
    );
    has(
        &got,
        &[
            ("GET /hello/:name", ".hello()"),
            ("GET /items", ".items()"),
            ("POST /items", ".items()"),
            ("POST /users", ".create()"),
        ],
    );
    assert!(got.iter().any(|(r, _)| r == "GET /users/{id}"), "{got:#?}");
    let links: Vec<(String, String)> = calls(&g).into_iter().map(|(a, b, _)| (a, b)).collect();
    assert!(
        links.iter().any(|(from, to)| from.contains("fetch") && to == "GET /users/{id}"),
        "{links:?}"
    );
}

/// C++: cpp-httplib's `svr.Get("/x", h)` on a declared `Server`, Crow's
/// `CROW_ROUTE(app, "/x")(h)` with `.methods(…)`, Drogon's
/// `registerHandler`; an httplib `Client` and cpr make requests, linked to
/// the routes. A header the file does not include reads nothing.
#[test]
fn cpp_httplib_crow_drogon_and_cpr() {
    let (got, g) = routes(
        "cpp",
        &[
            (
                "src/server.cpp",
                "#include \"httplib.h\"\n\nvoid handle_user(const httplib::Request& req, httplib::Response& res) {}\n\nint main() {\n  httplib::Server svr;\n  svr.Get(\"/hi\", [](const httplib::Request&, httplib::Response& res) { res.set_content(\"x\", \"text/plain\"); });\n  svr.Post(\"/users/:id\", handle_user);\n  svr.listen(\"0.0.0.0\", 8080);\n}\n",
            ),
            (
                "src/crow_app.cpp",
                "#include \"crow.h\"\n\ncrow::response create_json(const crow::request& req) { return {}; }\n\nvoid setup(crow::SimpleApp& app) {\n  CROW_ROUTE(app, \"/add/<int>/<int>\")([](int a, int b) { return a + b; });\n  CROW_ROUTE(app, \"/json\").methods(\"POST\"_method, \"PUT\"_method)(create_json);\n}\n",
            ),
            (
                "src/drogon_app.cpp",
                "#include <drogon/drogon.h>\nusing namespace drogon;\n\nvoid wire() {\n  app().registerHandler(\"/test?username={name}\", [](const HttpRequestPtr& req, std::function<void(const HttpResponsePtr&)>&& cb) {}, {Get, Post});\n}\n",
            ),
            (
                "src/client.cpp",
                "#include \"httplib.h\"\n#include <cpr/cpr.h>\n\nvoid ping() {\n  httplib::Client cli(\"http://localhost:8080\");\n  auto r = cli.Get(\"/hi\");\n}\n\nvoid fetch() {\n  auto p = cpr::Post(cpr::Url{\"http://localhost:8080/users/7\"}, cpr::Body{\"x\"});\n}\n",
            ),
            (
                "src/other.cpp",
                "#include \"store.h\"\n\nvoid put(Store& s) { s.Get(\"/x\", [](int) {}); }\n",
            ),
        ],
    );
    has(
        &got,
        &[
            ("POST /users/:id", "handle_user()"),
            ("POST /json", "create_json()"),
            ("PUT /json", "create_json()"),
        ],
    );
    for r in ["GET /hi", "GET /add/<int>/<int>", "GET /test", "POST /test"] {
        assert!(got.iter().any(|(x, _)| x == r), "{r} in {got:#?}");
    }
    assert!(!got.iter().any(|(x, _)| x == "GET /x"), "{got:#?}");
    let links: Vec<(String, String)> = calls(&g).into_iter().map(|(a, b, _)| (a, b)).collect();
    assert!(links.iter().any(|(f, t)| f.contains("ping") && t == "GET /hi"), "{links:?}");
    assert!(links.iter().any(|(f, t)| f.contains("fetch") && t == "POST /users/:id"), "{links:?}");
}

/// C: CivetWeb, Ulfius (a prefix `#define`d as a string), Mongoose (the
/// function testing the URI handles it) and libonion register routes;
/// libcurl's `CURLOPT_URL` is a request, POST when the same function sets
/// `CURLOPT_POSTFIELDS` on the handle. A header the file does not include
/// reads nothing.
#[test]
fn c_civetweb_ulfius_mongoose_onion_and_curl() {
    let (got, g) = routes(
        "c",
        &[
            (
                "src/civet.c",
                "#include \"civetweb.h\"\n\nstatic int list_items(struct mg_connection *conn, void *data) { return 200; }\n\nvoid start(struct mg_context *ctx) {\n  mg_set_request_handler(ctx, \"/api/items\", list_items, 0);\n}\n",
            ),
            (
                "src/ulf.c",
                "#include <ulfius.h>\n\n#define PREFIX \"/api/v1\"\n\nint get_user(const struct _u_request *req, struct _u_response *res, void *data) { return 0; }\n\nint main(void) {\n  struct _u_instance instance;\n  ulfius_add_endpoint_by_val(&instance, \"GET\", PREFIX, \"/users/:id\", 0, &get_user, NULL);\n  return 0;\n}\n",
            ),
            (
                "src/mg.c",
                "#include \"mongoose.h\"\n\nstatic void ev_handler(struct mg_connection *c, int ev, void *ev_data) {\n  if (ev == MG_EV_HTTP_MSG) {\n    struct mg_http_message *hm = (struct mg_http_message *) ev_data;\n    if (mg_match(hm->uri, mg_str(\"/api/stats\"), NULL)) {\n      mg_http_reply(c, 200, \"\", \"{}\");\n    } else if (mg_http_match_uri(hm, \"/api/health\")) {\n      mg_http_reply(c, 200, \"\", \"ok\");\n    }\n  }\n}\n",
            ),
            (
                "src/on.c",
                "#include <onion/onion.h>\n#include <onion/url.h>\n\nonion_connection_status index_page(void *_, onion_request *req, onion_response *res) { return OCS_PROCESSED; }\n\nvoid wire(onion_url *urls) {\n  onion_url_add(urls, \"^about$\", index_page);\n  onion_url_add(urls, \"^static/(.*)\", index_page);\n}\n",
            ),
            (
                "src/client.c",
                "#include <curl/curl.h>\n\nvoid fetch_items(void) {\n  CURL *h = curl_easy_init();\n  curl_easy_setopt(h, CURLOPT_URL, \"http://localhost:8080/api/items\");\n  curl_easy_perform(h);\n}\n\nvoid send_user(void) {\n  CURL *h = curl_easy_init();\n  curl_easy_setopt(h, CURLOPT_URL, \"http://localhost:8080/api/v1/users/7\");\n  curl_easy_setopt(h, CURLOPT_CUSTOMREQUEST, \"GET\");\n  curl_easy_perform(h);\n}\n",
            ),
            (
                "src/other.c",
                "#include \"store.h\"\n\nint list(void *conn) { return 0; }\n\nvoid put(void *ctx) { mg_set_request_handler(ctx, \"/x\", list, 0); }\n",
            ),
        ],
    );
    has(
        &got,
        &[
            ("ANY /api/items", "list_items()"),
            ("GET /api/v1/users/:id", "get_user()"),
            ("ANY /api/stats", "ev_handler()"),
            ("ANY /api/health", "ev_handler()"),
            ("ANY /about", "index_page()"),
        ],
    );
    assert!(!got.iter().any(|(x, _)| x == "ANY /x" || x.starts_with("ANY /static")), "{got:#?}");
    let links: Vec<(String, String)> = calls(&g).into_iter().map(|(a, b, _)| (a, b)).collect();
    assert!(
        links.iter().any(|(f, t)| f.contains("fetch_items") && t == "ANY /api/items"),
        "{links:?}"
    );
    assert!(
        links.iter().any(|(f, t)| f.contains("send_user") && t == "GET /api/v1/users/:id"),
        "{links:?}"
    );
}
