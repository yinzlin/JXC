#[cfg(feature = "sqlite")]
mod sqlite {
    use std::sync::Arc;

    use chrono::Utc;
    use jxc_application::{
        ActorContext, AdminBootstrap, FoundationService, FoundationWritePort, Migrator,
    };
    use jxc_contracts::*;
    use jxc_domain::*;
    use jxc_infrastructure::{
        SqliteAdminBootstrap, SqliteFoundationWriter, SqliteMigrator, SqliteRepositories,
    };
    use serde_json::json;
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

    async fn pool() -> sqlx::SqlitePool {
        let options = SqliteConnectOptions::new()
            .in_memory(true)
            .foreign_keys(true)
            .busy_timeout(std::time::Duration::from_secs(5));
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        SqliteMigrator(pool.clone()).migrate().await.unwrap();
        pool
    }

    fn admin(tenant_id: TenantId, user_id: UserId) -> ActorContext {
        ActorContext {
            tenant_id,
            user_id,
            role: Role::Admin,
        }
    }

    #[tokio::test]
    async fn bootstrap_seeds_defaults_and_foundation_writes_are_idempotent() {
        let pool = pool().await;
        let tenant_id = TenantId::new();
        let user = User {
            id: UserId::new(),
            tenant_id,
            username: "admin".into(),
            password_hash: "unused".into(),
            display_name: "管理员".into(),
            role: Role::Admin,
            active: true,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };
        SqliteAdminBootstrap(pool.clone())
            .bootstrap_if_empty(tenant_id, "基础资料测试租户", &user)
            .await
            .unwrap();

        let repositories = Arc::new(SqliteRepositories::new(pool.clone()));
        let writer: Arc<dyn FoundationWritePort> =
            Arc::new(SqliteFoundationWriter::new(pool.clone()));
        let service = FoundationService::new(repositories.foundation_repository(), writer);
        let actor = admin(tenant_id, user.id);

        let initial_company = service.company(actor).await.unwrap();
        assert_eq!(initial_company.name, "基础资料测试租户");
        assert_eq!(initial_company.tenant_id, tenant_id.as_uuid());
        let other_tenant_id = TenantId::new();
        sqlx::query("INSERT INTO tenants (id, name) VALUES (?1, ?2)")
            .bind(other_tenant_id.to_string())
            .bind("其他租户")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO company_profiles (tenant_id, name) VALUES (?1, ?2)")
            .bind(other_tenant_id.to_string())
            .bind("其他租户")
            .execute(&pool)
            .await
            .unwrap();
        let other_actor = ActorContext {
            tenant_id: other_tenant_id,
            user_id: UserId::new(),
            role: Role::Admin,
        };
        assert_eq!(service.company(other_actor).await.unwrap().name, "其他租户");
        let sales_actor = ActorContext {
            tenant_id,
            user_id: user.id,
            role: Role::Sales,
        };
        assert!(
            service
                .save_company(
                    sales_actor,
                    SaveCompanyRequest {
                        name: "无权修改".into(),
                        short_name: None,
                        unified_social_credit_code: None,
                        contact_name: None,
                        phone: None,
                        email: None,
                        address: None,
                        invoice_title: None,
                        tax_number: None,
                        invoice_address: None,
                        invoice_phone: None,
                        invoice_email: None,
                        bank_name: None,
                        bank_account_name: None,
                        bank_account_no: None,
                        remark: None,
                    },
                    "company-forbidden"
                )
                .await
                .is_err()
        );
        let company_request = SaveCompanyRequest {
            name: "示例商贸有限公司".into(),
            short_name: Some(" 示例商贸 ".into()),
            unified_social_credit_code: Some("91310000EXAMPLE0001".into()),
            contact_name: Some("李四".into()),
            phone: Some("021-00000000".into()),
            email: Some("office@example.com".into()),
            address: Some("上海市示例路 1 号".into()),
            invoice_title: Some("示例商贸有限公司".into()),
            tax_number: Some("91310000EXAMPLE0001".into()),
            invoice_address: Some("上海市示例路 2 号".into()),
            invoice_phone: Some("021-00000001".into()),
            invoice_email: Some("invoice@example.com".into()),
            bank_name: Some("示例银行上海分行".into()),
            bank_account_name: Some("示例商贸有限公司".into()),
            bank_account_no: Some("6222000000000000000".into()),
            remark: Some("  ".into()),
        };
        let company = service
            .save_company(actor, company_request.clone(), "company-00000001")
            .await
            .unwrap();
        assert_eq!(company.name, "示例商贸有限公司");
        assert_eq!(company.short_name.as_deref(), Some("示例商贸"));
        assert_eq!(company.contact_name.as_deref(), Some("李四"));
        assert_eq!(company.invoice_title.as_deref(), Some("示例商贸有限公司"));
        assert_eq!(company.tax_number.as_deref(), Some("91310000EXAMPLE0001"));
        assert_eq!(company.bank_name.as_deref(), Some("示例银行上海分行"));
        assert_eq!(
            company.bank_account_no.as_deref(),
            Some("6222000000000000000")
        );
        assert_eq!(company.remark, None);
        let company_replay = service
            .save_company(
                actor,
                SaveCompanyRequest {
                    name: "重复请求不应覆盖".into(),
                    ..company_request
                },
                "company-00000001",
            )
            .await
            .unwrap();
        assert_eq!(company, company_replay);
        let tenant_name: String = sqlx::query_scalar("SELECT name FROM tenants WHERE id=?1")
            .bind(tenant_id.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(tenant_name, "示例商贸有限公司");
        assert_eq!(service.company(other_actor).await.unwrap().name, "其他租户");

        let dictionaries = service.list_dictionary_entries(actor, None).await.unwrap();
        assert_eq!(dictionaries.len(), 19);
        assert!(dictionaries.iter().any(|item| {
            item.dictionary_type == DictionaryType::Currency && item.code == "CNY"
        }));
        let settings = service.list_settings(actor).await.unwrap();
        assert_eq!(settings.len(), 9);
        assert!(settings.iter().any(|item| {
            item.setting_key == "inventory.costing_method" && item.value == json!("moving_average")
        }));

        let department_request = SaveDepartmentRequest {
            code: "D-SALES".into(),
            name: "销售部".into(),
            parent_id: None,
            active: true,
        };
        let department = service
            .save_department(actor, None, department_request.clone(), "dept-00000001")
            .await
            .unwrap();
        let replayed = service
            .save_department(actor, None, department_request, "dept-00000001")
            .await
            .unwrap();
        assert_eq!(department.id, replayed.id);

        let child = service
            .save_department(
                actor,
                None,
                SaveDepartmentRequest {
                    code: "D-SALES-EAST".into(),
                    name: "华东销售部".into(),
                    parent_id: Some(department.id),
                    active: true,
                },
                "dept-00000002",
            )
            .await
            .unwrap();
        let cycle = service
            .save_department(
                actor,
                Some(department.id.into()),
                SaveDepartmentRequest {
                    code: "D-SALES".into(),
                    name: "销售部".into(),
                    parent_id: Some(child.id),
                    active: true,
                },
                "dept-00000003",
            )
            .await
            .unwrap_err();
        assert!(cycle.to_string().contains("循环"));

        let employee_request = SaveEmployeeRequest {
            code: "E-001".into(),
            name: "张三".into(),
            department_id: Some(department.id),
            roles: vec![EmployeeRole::Sales],
            phone: Some("13800000000".into()),
            active: true,
        };
        let employee = service
            .save_employee(actor, None, employee_request.clone(), "employee-000001")
            .await
            .unwrap();
        let replayed_employee = service
            .save_employee(actor, None, employee_request, "employee-000001")
            .await
            .unwrap();
        assert_eq!(employee.id, replayed_employee.id);

        let group_request = SaveUnitGroupRequest {
            code: "COUNT".into(),
            name: "数量单位组".into(),
            active: true,
            units: vec![
                UnitGroupUnitDto {
                    id: None,
                    name: "件".into(),
                    factor_to_base: rust_decimal::Decimal::ONE,
                    is_base: true,
                    active: true,
                },
                UnitGroupUnitDto {
                    id: None,
                    name: "箱".into(),
                    factor_to_base: rust_decimal::Decimal::from(12),
                    is_base: false,
                    active: true,
                },
            ],
        };
        let group = service
            .save_unit_group(actor, None, group_request.clone(), "unit-group-00001")
            .await
            .unwrap();
        let replayed_group = service
            .save_unit_group(actor, None, group_request, "unit-group-00001")
            .await
            .unwrap();
        assert_eq!(group.id, replayed_group.id);
        assert_eq!(group.units.len(), 2);
        assert_eq!(replayed_group.units.len(), 2);

        let dictionary_request = SaveDictionaryEntryRequest {
            dictionary_type: DictionaryType::Region,
            code: "CN-EAST".into(),
            name: "华东".into(),
            sort_order: 0,
            active: true,
        };
        let dictionary = service
            .save_dictionary_entry(actor, None, dictionary_request.clone(), "dictionary-00001")
            .await
            .unwrap();
        let replayed_dictionary = service
            .save_dictionary_entry(actor, None, dictionary_request, "dictionary-00001")
            .await
            .unwrap();
        assert_eq!(dictionary.id, replayed_dictionary.id);

        let setting_request = SaveSystemSettingRequest {
            setting_key: "inventory.costing_method".into(),
            value: json!("monthly_average"),
            description: Some("测试参数".into()),
        };
        let setting = service
            .save_setting(actor, setting_request.clone(), "setting-00000001")
            .await
            .unwrap();
        let replayed_setting = service
            .save_setting(
                actor,
                SaveSystemSettingRequest {
                    value: json!("fifo"),
                    ..setting_request
                },
                "setting-00000001",
            )
            .await
            .unwrap();
        assert_eq!(setting.value, json!("monthly_average"));
        assert_eq!(replayed_setting.value, json!("monthly_average"));
        assert_eq!(service.list_settings(actor).await.unwrap().len(), 9);
    }
}

#[cfg(feature = "postgres")]
mod postgres {
    #[path = "../support/mod.rs"]
    mod support;

    use chrono::Utc;
    use jxc_application::{
        ActorContext, AdminBootstrap, FoundationService, FoundationWritePort, Migrator,
    };
    use jxc_contracts::*;
    use jxc_domain::*;
    use jxc_infrastructure::{PgAdminBootstrap, PgFoundationWriter, PgMigrator, PgRepositories};
    use serde_json::json;
    use sqlx::PgPool;

    fn database_url() -> String {
        support::postgres_test_database_url("JXC_INFRA_TEST_DATABASE_URL")
    }

    #[tokio::test]
    #[ignore = "requires JXC_INFRA_TEST_DATABASE_URL and a disposable PostgreSQL database"]
    async fn postgres_foundation_bootstrap_and_write_path_are_available() {
        let pool = PgPool::connect(&database_url()).await.unwrap();
        sqlx::query("DROP SCHEMA IF EXISTS public CASCADE")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("CREATE SCHEMA public")
            .execute(&pool)
            .await
            .unwrap();
        PgMigrator(pool.clone()).migrate().await.unwrap();

        let tenant_id = TenantId::new();
        let user = User {
            id: UserId::new(),
            tenant_id,
            username: "admin".into(),
            password_hash: "unused".into(),
            display_name: "管理员".into(),
            role: Role::Admin,
            active: true,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };
        PgAdminBootstrap(pool.clone())
            .bootstrap_if_empty(tenant_id, "基础资料测试租户", &user)
            .await
            .unwrap();

        let repositories = PgRepositories::new(pool.clone());
        let writer: std::sync::Arc<dyn FoundationWritePort> =
            std::sync::Arc::new(PgFoundationWriter::new(pool.clone()));
        let service = FoundationService::new(repositories.foundation_repository(), writer);
        let actor = ActorContext {
            tenant_id,
            user_id: user.id,
            role: Role::Admin,
        };
        assert_eq!(
            service
                .list_dictionary_entries(actor, None)
                .await
                .unwrap()
                .len(),
            19
        );
        assert_eq!(service.list_settings(actor).await.unwrap().len(), 9);
        let initial_company = service.company(actor).await.unwrap();
        assert_eq!(initial_company.name, "基础资料测试租户");
        let company = service
            .save_company(
                actor,
                SaveCompanyRequest {
                    name: "PostgreSQL 示例公司".into(),
                    short_name: Some("PG 示例".into()),
                    unified_social_credit_code: Some("91310000EXAMPLE0002".into()),
                    contact_name: Some("王五".into()),
                    phone: None,
                    email: None,
                    address: None,
                    invoice_title: Some("PostgreSQL 示例公司".into()),
                    tax_number: Some("91310000EXAMPLE0002".into()),
                    invoice_address: Some("北京市示例路 3 号".into()),
                    invoice_phone: None,
                    invoice_email: None,
                    bank_name: Some("示例银行北京分行".into()),
                    bank_account_name: Some("PostgreSQL 示例公司".into()),
                    bank_account_no: Some("6222000000000000001".into()),
                    remark: None,
                },
                "pg-company-000001",
            )
            .await
            .unwrap();
        assert_eq!(company.name, "PostgreSQL 示例公司");
        assert_eq!(company.short_name.as_deref(), Some("PG 示例"));
        assert_eq!(
            company.invoice_title.as_deref(),
            Some("PostgreSQL 示例公司")
        );
        assert_eq!(
            company.bank_account_no.as_deref(),
            Some("6222000000000000001")
        );
        assert_eq!(service.company(actor).await.unwrap(), company);
        service
            .save_department(
                actor,
                None,
                SaveDepartmentRequest {
                    code: "D-SALES".into(),
                    name: "销售部".into(),
                    parent_id: None,
                    active: true,
                },
                "pg-dept-0000001",
            )
            .await
            .unwrap();
        let setting_request = SaveSystemSettingRequest {
            setting_key: "inventory.costing_method".into(),
            value: json!("monthly_average"),
            description: Some("PostgreSQL 幂等测试".into()),
        };
        let setting = service
            .save_setting(actor, setting_request.clone(), "pg-setting-000001")
            .await
            .unwrap();
        let replayed = service
            .save_setting(
                actor,
                SaveSystemSettingRequest {
                    value: json!("fifo"),
                    ..setting_request
                },
                "pg-setting-000001",
            )
            .await
            .unwrap();
        assert_eq!(setting.value, json!("monthly_average"));
        assert_eq!(replayed.value, json!("monthly_average"));
        pool.close().await;
    }
}
