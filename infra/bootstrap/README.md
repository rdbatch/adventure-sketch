# Deploy role bootstrap (plain CloudFormation)

`github-deploy-role.yaml` creates the IAM role GitHub Actions assumes to deploy Adventure Sketch. It is the hand-run twin of `infra/lib/oidc-stack.ts`. A test (`infra/test/cfn-role.test.ts`) keeps the two in sync. Create it once per account, before the first deploy. The template contains no account ids.

Roles: `adventure-sketch-github-deploy-<Stage>`. Trust: repo `rdbatch/adventure-sketch`, GitHub environment `<Stage>` only.

## Parameters

| Name | Default | Meaning |
|---|---|---|
| `Stage` | none | `dev` or `prod` |
| `GitHubRepo` | `rdbatch/adventure-sketch` | repo allowed to assume the role |
| `GitHubRepoImmutable` | `rdbatch@543635/adventure-sketch@1489895812` | same repo in the immutable-subject form (accounts with immutable OIDC subjects emit this; both forms are trusted) |
| `OidcProviderArn` | empty | existing GitHub OIDC provider; empty means `arn:aws:iam::<this account>:oidc-provider/token.actions.githubusercontent.com` |
| `CreateOidcProvider` | `false` | `true` creates the provider (only one per account) |
| `WebRegion` | `us-east-2` | region of the Adventure Sketch stack |

## Prerequisite

Bootstrap CDK in both regions (the WAF stack is in us-east-1): `npx cdk bootstrap aws://<account>/us-east-2 aws://<account>/us-east-1`.

## Dev (account <DEV_ACCOUNT_ID>, provider already exists)

Use credentials for the dev account.

```bash
aws cloudformation deploy \
  --region us-east-2 \
  --stack-name adventure-sketch-github-deploy-dev \
  --template-file infra/bootstrap/github-deploy-role.yaml \
  --capabilities CAPABILITY_NAMED_IAM \
  --parameter-overrides Stage=dev \
    OidcProviderArn=arn:aws:iam::<DEV_ACCOUNT_ID>:oidc-provider/token.actions.githubusercontent.com
```

To update the existing dev stack, keep `--stack-name triplan-github-deploy-dev`. CloudFormation changes its role name to `adventure-sketch-github-deploy-dev` in place.

## Prod (account <PROD_ACCOUNT_ID>)

Use credentials for the prod account. If the account has no GitHub provider yet, add `CreateOidcProvider=true`. If it has one, leave it out.

```bash
aws cloudformation deploy \
  --region us-east-2 \
  --stack-name adventure-sketch-github-deploy-prod \
  --template-file infra/bootstrap/github-deploy-role.yaml \
  --capabilities CAPABILITY_NAMED_IAM \
  --parameter-overrides Stage=prod CreateOidcProvider=true
```

`create-stack` works too:

```bash
aws cloudformation create-stack --region us-east-2 --stack-name adventure-sketch-github-deploy-prod \
  --template-body file://infra/bootstrap/github-deploy-role.yaml \
  --capabilities CAPABILITY_NAMED_IAM \
  --parameters ParameterKey=Stage,ParameterValue=prod ParameterKey=CreateOidcProvider,ParameterValue=true
```

## Read the role ARN

```bash
aws cloudformation describe-stacks --region us-east-2 --stack-name adventure-sketch-github-deploy-dev \
  --query "Stacks[0].Outputs[?OutputKey=='RoleArn'].OutputValue" --output text
```

## GitHub settings

The workflows do not read a role-ARN secret. `deploy.yml` builds the ARN itself as `arn:aws:iam::<account_id>:role/adventure-sketch-github-deploy-<stage>`. So `AWS_DEPLOY_ROLE_ARN` is not needed. The role policy lists both `triplan*` and `adventure-sketch*` resource names.

- Dev: set the secret `ACCOUNT_ID` of the GitHub environment `dev` to the dev account id (Settings > Environments > dev > Environment secrets).
- Prod: set `ACCOUNT_ID` of the environment `prod` the same way. Prod runs only after the environment's approval.
- The deploy job fails early if `ACCOUNT_ID` is unset. Environment secrets are readable only inside a job bound to that environment.

Also create the GitHub environments `dev` and `prod` (see `.github/SETTINGS.md`). The trust policy only accepts jobs that run in the environment named like the stage.

## Remove

Delete the stack. If you created the provider with it, other roles that use the provider stop working.
