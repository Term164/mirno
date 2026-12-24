const { address, repository } = __SITE__;

export { address };

/** Whether the repository can be opened by everyone. Until then nothing links to it. */
export const sourceIsPublic = repository.public;

export const repositoryUrl = repository.url;

/** The address of a file of the repository. */
export const fileUrl = (path: string) => `${repository.url}/blob/${repository.branch}/${path}`;
